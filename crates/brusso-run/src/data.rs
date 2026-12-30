//! The runner's data files: CSV with a header row, or a JSON array of objects.

use std::path::Path;

use serde_json::{Map, Value};

/// One map of variables per iteration.
pub type Rows = Vec<Map<String, Value>>;

/// Reads `path` as JSON if it ends in `.json`, otherwise as CSV.
pub fn load(path: &Path) -> Result<Rows, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let rows = if json {
        parse_json(&text)
    } else {
        parse_csv(&text)
    };
    let rows = rows.map_err(|e| format!("{}: {e}", path.display()))?;
    if rows.is_empty() {
        return Err(format!("{} has no rows", path.display()));
    }
    Ok(rows)
}

/// Values are text, trimmed; empty lines are skipped.
pub fn parse_csv(text: &str) -> Result<Rows, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers = reader.headers().map_err(|e| e.to_string())?.clone();
    reader
        .records()
        .map(|record| {
            let record = record.map_err(|e| e.to_string())?;
            Ok(headers
                .iter()
                .zip(record.iter())
                .map(|(name, value)| (name.to_string(), Value::from(value)))
                .collect())
        })
        .collect()
}

/// Values keep their JSON type.
pub fn parse_json(text: &str) -> Result<Rows, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Value::Array(items) = value else {
        return Err("the file must hold an array of objects".to_string());
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::Object(row) => Ok(row),
            _ => Err("every entry of the array must be an object".to_string()),
        })
        .collect()
}
