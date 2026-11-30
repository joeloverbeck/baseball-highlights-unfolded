//! JSON that keeps the source key order and is written as Python's
//! `json.dumps(value, indent=2)` writes it, because staged digests depend on those bytes.
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::fmt::{self, Write};

#[derive(Clone, Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes).map_err(|error| error.to_string())
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    /// Replace the member in place, or append it, as assigning to a Python dict does.
    pub fn set(&mut self, key: &str, value: Json) {
        if let Json::Object(members) = self {
            match members.iter_mut().find(|(name, _)| name == key) {
                Some((_, slot)) => *slot = value,
                None => members.push((key.to_owned(), value)),
            }
        }
    }

    /// Python's `==` on decoded JSON: numbers and booleans compare by value, and
    /// objects ignore member order.
    pub fn same(&self, other: &Json) -> bool {
        use Json::*;
        match (self.number(), other.number()) {
            (Some(left), Some(right)) => return left.equals(&right),
            (Some(_), None) | (None, Some(_)) => return false,
            (None, None) => {}
        }
        match (self, other) {
            (Null, Null) => true,
            (Str(left), Str(right)) => left == right,
            (Array(left), Array(right)) => {
                left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a.same(b))
            }
            (Object(left), Object(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .all(|(key, value)| other.get(key).is_some_and(|found| value.same(found)))
            }
            _ => false,
        }
    }

    fn number(&self) -> Option<Number> {
        match *self {
            Json::Bool(value) => Some(Number::Int(value.into())),
            Json::Int(value) => Some(Number::Int(value)),
            Json::Float(value) => Some(Number::Float(value)),
            _ => None,
        }
    }

    /// The text Python's `json.dumps(self, indent=2)` produces.
    pub fn python_indented(&self) -> String {
        let mut text = String::new();
        self.write(&mut text, 0);
        text
    }

    fn write(&self, out: &mut String, level: usize) {
        let open = |out: &mut String, items: usize, bracket: char| {
            out.push(bracket);
            if items > 0 {
                out.push('\n');
            }
        };
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Int(value) => write!(out, "{value}").unwrap(),
            Json::Float(value) => out.push_str(&python_float(*value)),
            Json::Str(text) => write_string(out, text),
            Json::Array(items) => {
                open(out, items.len(), '[');
                for (index, item) in items.iter().enumerate() {
                    separate(out, index, level + 1);
                    item.write(out, level + 1);
                }
                close(out, items.len(), level, ']');
            }
            Json::Object(members) => {
                open(out, members.len(), '{');
                for (index, (key, value)) in members.iter().enumerate() {
                    separate(out, index, level + 1);
                    write_string(out, key);
                    out.push_str(": ");
                    value.write(out, level + 1);
                }
                close(out, members.len(), level, '}');
            }
        }
    }
}

enum Number {
    Int(i128),
    Float(f64),
}

impl Number {
    fn equals(&self, other: &Number) -> bool {
        match (self, other) {
            (Number::Int(left), Number::Int(right)) => left == right,
            (Number::Float(left), Number::Float(right)) => left == right,
            (Number::Int(int), Number::Float(float)) | (Number::Float(float), Number::Int(int)) => {
                *int as f64 == *float
            }
        }
    }
}

fn separate(out: &mut String, index: usize, level: usize) {
    if index > 0 {
        out.push_str(",\n");
    }
    out.push_str(&"  ".repeat(level));
}

fn close(out: &mut String, items: usize, level: usize, bracket: char) {
    if items > 0 {
        out.push('\n');
        out.push_str(&"  ".repeat(level));
    }
    out.push(bracket);
}

/// A string as Python writes it with `ensure_ascii`: every character outside
/// printable ASCII becomes a lowercase `\uXXXX` escape, using surrogate pairs.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(character),
            _ => {
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    write!(out, "\\u{unit:04x}").unwrap();
                }
            }
        }
    }
    out.push('"');
}

/// Python's `repr` of a finite float: the shortest round-trip digits, with an
/// exponent below 1e-4 and from 1e16, written as `e-05` or `e+16`.
fn python_float(value: f64) -> String {
    // Rust's Debug uses the same digits and the same exponent thresholds.
    let text = format!("{value:?}");
    match text.split_once('e') {
        None => text,
        Some((mantissa, exponent)) => {
            let (sign, digits) = match exponent.strip_prefix('-') {
                Some(digits) => ('-', digits),
                None => ('+', exponent),
            };
            format!("{mantissa}e{sign}{digits:0>2}")
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Int(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Int(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
        Ok(Json::Float(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::Str(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Json, E> {
        Ok(Json::Str(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        // A repeated key keeps its first position and its last value, as in Python.
        let mut object = Json::Object(Vec::new());
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            object.set(&key, value);
        }
        Ok(object)
    }
}

#[cfg(test)]
mod tests {
    use super::Json;

    #[test]
    fn writes_what_python_json_dumps_with_indent_two_writes() {
        let source = r#"{"b":[1,2.0,1e-05,1e16,1.5e+16,0.0001,-0.0,123456789012345.6,1e300],
            "a":"Zoë – 🎉\u0007\"\\\n\t\u007f/","e":[],"o":{},"n":null,"t":true,"f":false,
            "x":{"k":[{}]}}"#;
        // Printed by Python 3.14: json.dumps(json.loads(source), indent=2) + "\n".
        let expected = "{\n  \"b\": [\n    1,\n    2.0,\n    1e-05,\n    1e+16,\n    1.5e+16,\n    0.0001,\n    -0.0,\n    123456789012345.6,\n    1e+300\n  ],\n  \"a\": \"Zo\\u00eb \\u2013 \\ud83c\\udf89\\u0007\\\"\\\\\\n\\t\\u007f/\",\n  \"e\": [],\n  \"o\": {},\n  \"n\": null,\n  \"t\": true,\n  \"f\": false,\n  \"x\": {\n    \"k\": [\n      {}\n    ]\n  }\n}\n";
        let value = Json::parse(source.as_bytes()).unwrap();
        assert_eq!(value.python_indented() + "\n", expected);
    }

    #[test]
    fn a_repeated_key_keeps_its_first_position_and_last_value() {
        let value = Json::parse(br#"{"a":1,"b":2,"a":3}"#).unwrap();
        assert_eq!(value.python_indented(), "{\n  \"a\": 3,\n  \"b\": 2\n}");
    }

    #[test]
    fn compares_values_as_python_does() {
        let parse = |text: &str| Json::parse(text.as_bytes()).unwrap();
        assert!(parse("1").same(&parse("1.0")));
        assert!(parse("true").same(&parse("1")));
        assert!(parse(r#"{"a":1,"b":[2]}"#).same(&parse(r#"{"b":[2.0],"a":1}"#)));
        assert!(!parse(r#""1""#).same(&parse("1")));
        assert!(!parse("[1]").same(&parse("[1,1]")));
    }
}
