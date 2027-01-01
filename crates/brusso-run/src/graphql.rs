//! What a GraphQL server offers, read by introspection, and queries built by
//! picking fields from it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

mod complete;

pub use complete::{suggest, Kind, Suggestion};

/// Asks a server for the parts of its schema that [`Schema`] keeps.
pub const INTROSPECTION: &str = "query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      fields(includeDeprecated: true) {
        name
        args { name defaultValue type { ...TypeRef } }
        type { ...TypeRef }
        isDeprecated
      }
      inputFields { name defaultValue type { ...TypeRef } }
      enumValues(includeDeprecated: true) { name }
      possibleTypes { name }
    }
  }
}

fragment TypeRef on __Type {
  kind
  name
  ofType { kind name ofType { kind name ofType { kind name ofType { kind name
  ofType { kind name ofType { kind name ofType { kind name } } } } } } }
}
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Query,
    Mutation,
    Subscription,
}

impl Operation {
    pub const ALL: [Operation; 3] = [
        Operation::Query,
        Operation::Mutation,
        Operation::Subscription,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Operation::Query => "query",
            Operation::Mutation => "mutation",
            Operation::Subscription => "subscription",
        }
    }
}

/// The type of a field or argument.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeRef {
    /// The named type inside any lists.
    pub named: String,
    /// As GraphQL writes it, e.g. `[User!]!`.
    pub written: String,
    /// Not nullable.
    pub required: bool,
    pub list: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Argument {
    pub name: String,
    pub ty: TypeRef,
    pub has_default: bool,
}

impl Argument {
    /// A query is not valid without it.
    pub fn needed(&self) -> bool {
        self.ty.required && !self.has_default
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub args: Vec<Argument>,
    pub ty: TypeRef,
    pub deprecated: bool,
}

#[derive(Debug, Clone, Default)]
struct Type {
    kind: String,
    fields: Vec<Field>,
    input_fields: Vec<Argument>,
    values: Vec<String>,
    possible: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Schema {
    roots: [Option<String>; 3],
    types: BTreeMap<String, Type>,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn type_ref(value: &Value) -> TypeRef {
    match value.get("kind").and_then(Value::as_str) {
        Some("NON_NULL") => {
            let mut inner = type_ref(value.get("ofType").unwrap_or(&Value::Null));
            inner.written.push('!');
            inner.required = true;
            inner
        }
        Some("LIST") => {
            let inner = type_ref(value.get("ofType").unwrap_or(&Value::Null));
            TypeRef {
                written: format!("[{}]", inner.written),
                named: inner.named,
                required: false,
                list: true,
            }
        }
        _ => {
            let name = text(value, "name");
            TypeRef {
                written: name.clone(),
                named: name,
                required: false,
                list: false,
            }
        }
    }
}

fn argument(value: &Value) -> Argument {
    Argument {
        name: text(value, "name"),
        ty: type_ref(value.get("type").unwrap_or(&Value::Null)),
        has_default: value.get("defaultValue").is_some_and(|d| !d.is_null()),
    }
}

/// How deep an input object's own required fields are filled in.
const VALUE_DEPTH: usize = 4;

impl Schema {
    /// Reads the answer to [`INTROSPECTION`].
    pub fn parse(answer: &str) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(answer).map_err(|_| "the answer is not JSON".to_string())?;
        let data = value.get("data").unwrap_or(&value);
        let Some(schema) = data.get("__schema") else {
            let said = list(&value, "errors")
                .iter()
                .map(|e| text(e, "message"))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(if said.is_empty() {
                "the answer holds no schema".to_string()
            } else {
                said
            });
        };
        let root = |key: &str| {
            schema
                .get(key)
                .map(|t| text(t, "name"))
                .filter(|name| !name.is_empty())
        };
        let mut types = BTreeMap::new();
        for item in list(schema, "types") {
            let fields = list(item, "fields")
                .iter()
                .map(|field| Field {
                    name: text(field, "name"),
                    args: list(field, "args").iter().map(argument).collect(),
                    ty: type_ref(field.get("type").unwrap_or(&Value::Null)),
                    deprecated: field.get("isDeprecated") == Some(&Value::Bool(true)),
                })
                .collect();
            types.insert(
                text(item, "name"),
                Type {
                    kind: text(item, "kind"),
                    fields,
                    input_fields: list(item, "inputFields").iter().map(argument).collect(),
                    values: list(item, "enumValues")
                        .iter()
                        .map(|v| text(v, "name"))
                        .collect(),
                    possible: list(item, "possibleTypes")
                        .iter()
                        .map(|v| text(v, "name"))
                        .collect(),
                },
            );
        }
        Ok(Schema {
            roots: [
                root("queryType"),
                root("mutationType"),
                root("subscriptionType"),
            ],
            types,
        })
    }

    /// The type whose fields start an operation, if the server has any.
    pub fn root(&self, operation: Operation) -> Option<&str> {
        self.roots[operation as usize].as_deref()
    }

    pub fn fields(&self, name: &str) -> &[Field] {
        self.types.get(name).map_or(&[], |t| &t.fields)
    }

    /// The values of an enum.
    fn values(&self, name: &str) -> &[String] {
        self.types.get(name).map_or(&[], |t| &t.values)
    }

    fn input_fields(&self, name: &str) -> &[Argument] {
        self.types.get(name).map_or(&[], |t| &t.input_fields)
    }

    /// The types a fragment can be on.
    fn composite(&self) -> impl Iterator<Item = &str> {
        self.names(&["OBJECT", "INTERFACE", "UNION"])
    }

    /// The types a variable can have.
    fn inputs(&self) -> impl Iterator<Item = &str> {
        self.names(&["SCALAR", "ENUM", "INPUT_OBJECT"])
    }

    fn names(&self, kinds: &'static [&str]) -> impl Iterator<Item = &str> {
        self.types
            .iter()
            .filter(|(name, t)| !name.starts_with("__") && kinds.contains(&t.kind.as_str()))
            .map(|(name, _)| name.as_str())
    }

    /// The object types a union or interface can be.
    pub fn possible(&self, name: &str) -> &[String] {
        match self.types.get(name) {
            Some(t) if t.kind == "UNION" || t.kind == "INTERFACE" => &t.possible,
            _ => &[],
        }
    }

    /// Whether a field of this type needs fields picked inside it.
    pub fn has_fields(&self, name: &str) -> bool {
        self.types
            .get(name)
            .is_some_and(|t| matches!(t.kind.as_str(), "OBJECT" | "INTERFACE" | "UNION"))
    }

    /// A value to put in the variables for `ty`, to be changed by the user.
    fn sample(&self, ty: &TypeRef, depth: usize) -> Value {
        if ty.list {
            return Value::Array(Vec::new());
        }
        match ty.named.as_str() {
            "Int" => 0.into(),
            "Float" => 0.0.into(),
            "Boolean" => false.into(),
            "String" | "ID" => "".into(),
            name => match self.types.get(name) {
                Some(t) if t.kind == "ENUM" => t.values.first().cloned().unwrap_or_default().into(),
                Some(t) if t.kind == "INPUT_OBJECT" && depth < VALUE_DEPTH => Value::Object(
                    t.input_fields
                        .iter()
                        .filter(|f| f.needed())
                        .map(|f| (f.name.clone(), self.sample(&f.ty, depth + 1)))
                        .collect(),
                ),
                Some(t) if t.kind == "INPUT_OBJECT" => Value::Object(Map::new()),
                _ => Value::Null,
            },
        }
    }
}

/// What has been picked. A path is the field names from the root field down;
/// an argument is `(name)` under its field, a type of a union `...Name`.
pub type Picked = BTreeSet<Vec<String>>;

/// A query with the picked fields, and variables for its arguments. Empty when
/// nothing is picked.
pub fn build(schema: &Schema, operation: Operation, picked: &Picked) -> (String, String) {
    let Some(root) = schema.root(operation) else {
        return (String::new(), String::new());
    };
    let mut builder = Builder {
        schema,
        picked,
        variables: Vec::new(),
    };
    let body = builder.selection(root, &mut Vec::new(), 1);
    if body.is_empty() {
        return (String::new(), String::new());
    }
    let declared = builder
        .variables
        .iter()
        .map(|(name, ty, _)| format!("${name}: {}", ty.written))
        .collect::<Vec<_>>();
    let declared = if declared.is_empty() {
        String::new()
    } else {
        format!("({})", declared.join(", "))
    };
    let query = format!("{}{declared} {{\n{body}}}", operation.word());
    let variables: Map<String, Value> = builder
        .variables
        .iter()
        .map(|(name, ty, _)| (name.clone(), schema.sample(ty, 0)))
        .collect();
    let variables = if variables.is_empty() {
        String::new()
    } else {
        serde_json::to_string_pretty(&variables).unwrap_or_default()
    };
    (query, variables)
}

struct Builder<'a> {
    schema: &'a Schema,
    picked: &'a Picked,
    /// Name, type and the field path that uses it.
    variables: Vec<(String, TypeRef, Vec<String>)>,
}

impl Builder<'_> {
    /// Whether `path` or anything under it is picked.
    fn wanted(&self, path: &[String]) -> bool {
        self.picked
            .range(path.to_vec()..)
            .next()
            .is_some_and(|first| first.starts_with(path))
    }

    fn selection(&mut self, name: &str, path: &mut Vec<String>, depth: usize) -> String {
        let pad = "  ".repeat(depth);
        let mut out = String::new();
        let schema = self.schema;
        for field in schema.fields(name) {
            path.push(field.name.clone());
            if self.wanted(path) {
                out.push_str(&self.field(field, path, depth));
            }
            path.pop();
        }
        for possible in schema.possible(name) {
            path.push(format!("...{possible}"));
            if self.wanted(path) {
                let mut inner = self.selection(possible, path, depth + 1);
                if inner.is_empty() {
                    inner = format!("{pad}  __typename\n");
                }
                out.push_str(&format!("{pad}... on {possible} {{\n{inner}{pad}}}\n"));
            }
            path.pop();
        }
        out
    }

    fn field(&mut self, field: &Field, path: &mut Vec<String>, depth: usize) -> String {
        let pad = "  ".repeat(depth);
        let mut arguments = Vec::new();
        for argument in &field.args {
            path.push(format!("({})", argument.name));
            let chosen = self.picked.contains(path);
            path.pop();
            if !chosen && !argument.needed() {
                continue;
            }
            // Two fields may both take an `id`.
            let mut name = argument.name.clone();
            let mut number = 2;
            while self.variables.iter().any(|(used, ..)| *used == name) {
                name = format!("{}{number}", argument.name);
                number += 1;
            }
            arguments.push(format!("{}: ${name}", argument.name));
            self.variables
                .push((name, argument.ty.clone(), path.clone()));
        }
        let arguments = if arguments.is_empty() {
            String::new()
        } else {
            format!("({})", arguments.join(", "))
        };
        let head = format!("{pad}{}{arguments}", field.name);
        if !self.schema.has_fields(&field.ty.named) {
            return format!("{head}\n");
        }
        let mut inner = self.selection(&field.ty.named, path, depth + 1);
        if inner.is_empty() {
            inner = format!("{pad}  __typename\n");
        }
        format!("{head} {{\n{inner}{pad}}}\n")
    }
}
