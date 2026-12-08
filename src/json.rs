//! Minimal JSON writer for `--json`.
//!
//! The tool has no third-party dependencies, so this module implements just the
//! subset of JSON needed for the reports: null, numbers, strings, booleans,
//! arrays, and objects with static keys.

pub(crate) enum Value {
    Null,
    Number(u64),
    String(String),
    Bool(bool),
    Array(Vec<Value>),
    Object(Vec<(&'static str, Value)>),
}

pub(crate) fn render(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value, 0);
    out
}

fn write_value(out: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => write_string(out, text),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                push_indent(out, depth + 1);
                write_value(out, item, depth + 1);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, depth);
            out.push(']');
        }
        Value::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (index, (key, item)) in entries.iter().enumerate() {
                push_indent(out, depth + 1);
                write_string(out, key);
                out.push_str(": ");
                write_value(out, item, depth + 1);
                if index + 1 < entries.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, depth);
            out.push('}');
        }
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_nested_objects_and_arrays() {
        let value = Value::Object(vec![
            ("schema_version", Value::Number(1)),
            ("mode", Value::String("list".to_string())),
            ("empty", Value::Array(Vec::new())),
            (
                "ports",
                Value::Array(vec![Value::Number(3000), Value::Number(5173)]),
            ),
            ("error", Value::Null),
        ]);

        assert_eq!(
            render(&value),
            "{\n  \"schema_version\": 1,\n  \"mode\": \"list\",\n  \"empty\": [],\n  \
             \"ports\": [\n    3000,\n    5173\n  ],\n  \"error\": null\n}"
        );
    }

    #[test]
    fn escapes_strings() {
        let value = Value::String("a\"b\\c\nd\te\u{1}".to_string());
        assert_eq!(render(&value), "\"a\\\"b\\\\c\\nd\\te\\u0001\"");
    }
}
