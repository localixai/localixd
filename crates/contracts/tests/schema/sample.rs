//! Values made from a JSON Schema, seeded so a failure repeats: [`valid`] makes a value the
//! schema takes, [`mutants`] makes from it values one change away (a field dropped, added or
//! replaced by something of another kind or one past a bound), which the schema may take or
//! refuse. Only the keywords zod's export uses are read; a keyword or a pattern this does not
//! know fails the test, so a new kind of constraint in the contract is seen, never skipped.

use serde_json::{Map, Value, json};

/// splitmix64: small, fast and the same on every machine.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from `low` to `high`, both included, often one of the two.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        match self.next() % 4 {
            0 => low,
            1 => high,
            _ => low + self.next() % (high - low + 1),
        }
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[usize::try_from(self.next() % items.len() as u64).unwrap()]
    }

    fn coin(&mut self) -> bool {
        self.next().is_multiple_of(2)
    }
}

const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const SAFE: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
const HEX: &[u8] = b"0123456789abcdef";

fn text(rng: &mut Rng, alphabet: &[u8], length: u64) -> String {
    (0..length)
        .map(|_| char::from(*rng.pick(alphabet)))
        .collect()
}

/// A canonical whole number of 1 to `digits` digits.
fn digits(rng: &mut Rng, most: u32) -> String {
    rng.between(0, 10_u64.pow(most) - 1).to_string()
}

fn timestamp(rng: &mut Rng) -> String {
    let (year, month) = (rng.between(1970, 2400), rng.between(1, 12));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let day = rng.between(1, days);
    let (hour, minute, second) = (rng.between(0, 23), rng.between(0, 59), rng.between(0, 59));
    let fraction = if rng.coin() {
        format!(".{}", digits(rng, 3))
    } else {
        String::new()
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}Z")
}

/// A string a pattern of the contract takes. A pattern not here fails: add its maker.
fn patterned(rng: &mut Rng, pattern: &str, node: &Value) -> String {
    let epoch = |rng: &mut Rng| {
        let length = rng.between(8, 32);
        text(rng, SAFE, length)
    };
    match pattern {
        "^[0-9a-f]{32}$" => text(rng, HEX, 32),
        "^[0-9a-f]{64}$" => text(rng, HEX, 64),
        "^[A-Za-z0-9_-]{8,32}:(0|[1-9][0-9]{0,14})$" => {
            format!("{}:{}", epoch(rng), digits(rng, 15))
        }
        "^[A-Za-z0-9_-]{8,32}\\.(0|[1-9][0-9]{0,9})\\.(0|[1-9][0-9]{0,9})$" => {
            format!("{}.{}.{}", epoch(rng), digits(rng, 10), digits(rng, 10))
        }
        "^[^\\n\\r]*$" => plain(rng, node),
        "^[a-z0-9][a-z0-9_-]{0,63}$" => id(rng, b"abc0_-"),
        "^[a-z][a-z0-9-]*$" => id(rng, b"abc0-"),
        "^[a-z][a-z0-9_]*$" => id(rng, b"abc0_"),
        "^[A-Z_][A-Z0-9_]*$" => {
            let length = rng.between(0, 12);
            format!(
                "{}{}",
                char::from(*rng.pick(b"AZ_")),
                text(rng, b"AZ09_", length)
            )
        }
        _ if node.get("format").and_then(Value::as_str) == Some("date-time") => timestamp(rng),
        _ if node.get("format").and_then(Value::as_str) == Some("date") => {
            timestamp(rng).chars().take(10).collect()
        }
        _ => panic!("a pattern with no maker in sample.rs: {pattern}"),
    }
}

/// A lowercase letter, then up to 12 of `rest`.
fn id(rng: &mut Rng, rest: &[u8]) -> String {
    let length = rng.between(0, 12);
    format!(
        "{}{}",
        char::from(*rng.pick(LOWER)),
        text(rng, rest, length)
    )
}

/// A string within the node's lengths: lowercase letters, which every refinement of the
/// contract takes (a path inside a root, a branch, a title, a name).
fn plain(rng: &mut Rng, node: &Value) -> String {
    let min = node
        .get("minLength")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .max(1);
    let max = node
        .get("maxLength")
        .and_then(Value::as_u64)
        .unwrap_or(12)
        .min(min + 12);
    let length = rng.between(min, max);
    text(rng, LOWER, length)
}

fn integer(rng: &mut Rng, node: &Value) -> Value {
    let exclusive = node
        .get("exclusiveMinimum")
        .and_then(Value::as_i64)
        .map(|low| low + 1);
    let low = node
        .get("minimum")
        .and_then(Value::as_i64)
        .or(exclusive)
        .unwrap_or(-1000);
    let high = node
        .get("maximum")
        .and_then(Value::as_i64)
        .unwrap_or(low + 1000);
    // Near the low end most of the time, the high end sometimes: both edges matter.
    let span = u64::try_from(high - low).unwrap();
    let offset = match rng.next() % 4 {
        0 => span,
        _ => rng.between(0, span.min(1000)),
    };
    json!(low + i64::try_from(offset).unwrap())
}

fn number(rng: &mut Rng, node: &Value) -> Value {
    let low = node
        .get("minimum")
        .and_then(Value::as_f64)
        .unwrap_or(-1000.0);
    let high = node
        .get("maximum")
        .and_then(Value::as_f64)
        .unwrap_or(low + 1000.0);
    let step = f64::from(u32::try_from(rng.between(0, 8)).unwrap()) / 8.0;
    json!(low + (high - low) * step)
}

/// What a `$ref` names.
pub(crate) fn resolve<'a>(doc: &'a Value, node: &'a Value) -> &'a Value {
    match node.get("$ref").and_then(Value::as_str) {
        Some(target) => &doc["$defs"][target.trim_start_matches("#/$defs/")],
        None => node,
    }
}

/// The keywords sample.rs reads or may ignore: `x-side` and `x-method` only annotate the shape a
/// method names (ACP's own convention), they constrain no value.
const KNOWN: &[&str] = &[
    "type",
    "properties",
    "required",
    "propertyNames",
    "additionalProperties",
    "items",
    "pattern",
    "format",
    "minLength",
    "maxLength",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "minItems",
    "maxItems",
    "enum",
    "const",
    "anyOf",
    "$ref",
    "default",
    "description",
    "x-side",
    "x-method",
];

/// A value `node` takes.
pub(crate) fn valid(doc: &Value, node: &Value, rng: &mut Rng) -> Value {
    let node = resolve(doc, node);
    let Some(object) = node.as_object() else {
        return json!(rng.between(0, 9)); // `true`: anything
    };
    if let Some(unknown) = object.keys().find(|key| !KNOWN.contains(&key.as_str())) {
        panic!("a keyword sample.rs does not read: {unknown}");
    }
    if let Some(value) = object.get("const") {
        return value.clone();
    }
    if let Some(Value::Array(values)) = object.get("enum") {
        return rng.pick(values).clone();
    }
    if let Some(Value::Array(alternatives)) = object.get("anyOf") {
        return valid(doc, rng.pick(alternatives), rng);
    }
    let kind = match object.get("type") {
        Some(Value::Array(kinds)) => rng.pick(kinds).as_str().unwrap().to_owned(),
        Some(kind) => kind.as_str().unwrap().to_owned(),
        None => return json!(rng.between(0, 9)),
    };
    match kind.as_str() {
        "string" => match node.get("pattern").and_then(Value::as_str) {
            Some(pattern) => json!(patterned(rng, pattern, node)),
            None if node.get("format").is_some() => json!(timestamp(rng)),
            None => json!(plain(rng, node)),
        },
        "integer" => integer(rng, node),
        "number" => number(rng, node),
        "boolean" => json!(rng.coin()),
        "null" => Value::Null,
        "array" => {
            let min = node.get("minItems").and_then(Value::as_u64).unwrap_or(0);
            let max = node
                .get("maxItems")
                .and_then(Value::as_u64)
                .unwrap_or(3)
                .min(min + 3);
            let count = rng.between(min, max);
            json!(
                (0..count)
                    .map(|_| valid(doc, &node["items"], rng))
                    .collect::<Vec<_>>()
            )
        }
        "object" => object_value(doc, node, rng),
        other => panic!("a type sample.rs does not make: {other}"),
    }
}

fn object_value(doc: &Value, node: &Value, rng: &mut Rng) -> Value {
    let required: Vec<&str> = node["required"].as_array().map_or_else(Vec::new, |names| {
        names.iter().filter_map(Value::as_str).collect()
    });
    let mut out = Map::new();
    let empty = Map::new();
    let properties = node["properties"].as_object().unwrap_or(&empty);
    for (name, property) in properties {
        if required.contains(&name.as_str()) || rng.coin() {
            out.insert(name.clone(), valid(doc, property, rng));
        }
    }
    let extra = node
        .get("additionalProperties")
        .filter(|extra| extra.is_object());
    if let Some(extra) = extra {
        for name in required
            .iter()
            .filter(|name| !properties.contains_key(**name))
        {
            out.insert((*name).to_owned(), valid(doc, extra, rng));
        }
        // An open record (`_meta`, an update, a harness's variables): a key or two of its own,
        // each one its `propertyNames` takes.
        if required.is_empty() && properties.is_empty() {
            for n in 0..rng.between(0, 2) {
                let key = match node
                    .get("propertyNames")
                    .and_then(|names| names.get("pattern"))
                {
                    Some(_) => valid(doc, &node["propertyNames"], rng)
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    None => format!("key{n}"),
                };
                out.insert(key, valid(doc, extra, rng));
            }
        }
    }
    Value::Object(out)
}
