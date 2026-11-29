//! Values one change away from a valid one (the module doc of `sample.rs` says why).

use serde_json::{Value, json};

/// Values one change away from `value`, anywhere in it, each with where the change is: a JSON
/// Pointer with `*` for an array's index (`/paths/*`), so a place is named once for every index.
pub(crate) fn mutants(value: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    mutate(value, "", &mut |at, changed| {
        out.push((at.to_owned(), changed));
    });
    out
}

/// Each change of `value` at `at`, given to `emit` as the whole new value.
fn mutate(value: &Value, at: &str, emit: &mut dyn FnMut(&str, Value)) {
    for other in [
        json!(null),
        json!(""),
        json!("!"),
        json!("A"),
        json!("\n"),
        json!(-1),
    ] {
        emit(at, other);
    }
    for other in [json!(1.5), json!(true), json!(false), json!([]), json!({})] {
        emit(at, other);
    }
    match value {
        Value::String(text) => {
            emit(at, json!(format!("{text}a")));
            emit(at, json!(text.chars().skip(1).collect::<String>()));
            emit(at, json!("a".repeat(70_000)));
        }
        Value::Number(number) => {
            let n = number.as_f64().unwrap();
            for other in [n - 1.0, n + 1.0, 9_007_199_254_740_992.0] {
                emit(at, json!(other));
            }
            if let Some(n) = number.as_i64() {
                emit(at, json!(n + 1));
                emit(at, json!(n - 1));
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                let mut more = items.clone();
                more.push(first.clone());
                emit(at, Value::Array(more));
            }
            let inner = format!("{at}/*");
            for (index, item) in items.iter().enumerate() {
                mutate(item, &inner, &mut |place, changed| {
                    let mut copy = items.clone();
                    copy[index] = changed;
                    emit(place, Value::Array(copy));
                });
            }
        }
        Value::Object(fields) => {
            let mut more = fields.clone();
            more.insert("zzUnknown".into(), json!(1));
            emit(at, Value::Object(more));
            for (key, field) in fields {
                let mut less = fields.clone();
                less.remove(key);
                let inner = format!("{at}/{key}");
                emit(&inner, Value::Object(less));
                mutate(field, &inner, &mut |place, changed| {
                    let mut copy = fields.clone();
                    copy.insert(key.clone(), changed);
                    emit(place, Value::Object(copy));
                });
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}
