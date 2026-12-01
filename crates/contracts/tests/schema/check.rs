//! The walk of the contract that holds each Rust type to its shape in the schema (the
//! module doc of `tests/schema.rs` says what it checks).

use std::collections::BTreeSet;

use flowschema::Schema;
use localixd_contracts::ext::contract::Visit;
use localixd_contracts::ext::methods::{Call, Shape};
use localixd_contracts::ext::notifications::Notify;
use localixd_contracts::meta::MetaKey;
use serde_json::{Value, json};

use super::{mutants, sample};

/// Seeds per shape: each a fresh value and every mutant of it.
const SEEDS: u64 = 24;

/// Where Rust refuses what the schema takes, each with why. Mostly where zod refines a string
/// past what its JSON Schema export says (a `.refine`, a `.trim()` before the length): Rust
/// refuses what zod refuses. And where zod types a device id as any string though it carries
/// one (`deviceIdSchema` elsewhere): Rust keeps the one id type; the TypeScript contract should
/// say `deviceIdSchema` there too, and the rows go. Each place is the shape and the JSON Pointer
/// of the field, `*` for any index.
const REFINED: &[(&str, &str, &str)] = &[
    (
        "FilesReadParams",
        "/path",
        "an entry inside the root, never `\"\"`",
    ),
    ("FilesWriteParams", "/path", "an entry inside the root"),
    ("FilesMkdirParams", "/path", "an entry inside the root"),
    ("FilesRenameParams", "/from", "an entry inside the root"),
    ("FilesRenameParams", "/to", "an entry inside the root"),
    ("FilesDeleteParams", "/path", "an entry inside the root"),
    ("GitDiffParams", "/path", "an entry inside the root"),
    ("GitStageParams", "/paths/*", "an entry inside the root"),
    ("GitUnstageParams", "/paths/*", "an entry inside the root"),
    ("GitDiscardParams", "/paths/*", "an entry inside the root"),
    (
        "GitCheckoutParams",
        "/branch",
        "a branch name (`git check-ref-format`)",
    ),
    ("GitCommitParams", "/message", "trimmed before its length"),
    ("DevicesInviteParams", "/name", "trimmed before its length"),
    ("SessionRenameParams", "/title", "trimmed before its length"),
    ("DeviceGrant", "/device", "a device id typed as any string"),
    (
        "DaemonMeta",
        "/access/device",
        "a device id typed as any string",
    ),
    (
        "AccessChangedNotification",
        "/access/device",
        "a device id typed as any string",
    ),
    (
        "AccessAskParams",
        "/device/id",
        "a device id typed as any string",
    ),
];

pub(crate) fn schema_doc() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ai.localix.schema.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// `doc` with its root a reference to the shape `def`.
fn compiled(doc: &Value, def: &str) -> Schema {
    let one = json!({ "$schema": doc["$schema"], "$defs": doc["$defs"], "$ref": format!("#/$defs/{def}") });
    let schema = Schema::new(&one);
    assert_eq!(
        schema.unchecked(),
        Vec::<&str>::new(),
        "{def}: flowschema checks all of it"
    );
    schema
}

pub(crate) fn def_of(reference: &Value) -> String {
    def_named(&reference["$ref"])
}

/// The shape a plain reference string names (`"#/$defs/<Name>"`), as `x-methods` writes them.
pub(crate) fn def_named(reference: &Value) -> String {
    reference
        .as_str()
        .unwrap()
        .trim_start_matches("#/$defs/")
        .to_owned()
}

/// Whether every field `had` has is in `has`, with the same value; `null` is as absent.
fn keeps(has: &Value, had: &Value) -> bool {
    match (has, had) {
        (Value::Object(has), Value::Object(had)) => had.iter().all(|(key, value)| {
            value.is_null() && !has.contains_key(key)
                || has.get(key).is_some_and(|kept| keeps(kept, value))
        }),
        (Value::Array(has), Value::Array(had)) => {
            has.len() == had.len() && has.iter().zip(had).all(|(a, b)| keeps(a, b))
        }
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (a, b) => a == b,
    }
}

/// What a walk saw, and every drift it found.
#[derive(Default)]
pub(crate) struct Check {
    pub(crate) doc: Value,
    pub(crate) checked: BTreeSet<String>,
    pub(crate) methods: Vec<String>,
    pub(crate) client_methods: Vec<String>,
    pub(crate) notifications: Vec<String>,
    pub(crate) meta: Vec<(String, String)>,
    pub(crate) errors: Vec<(String, String)>,
    pub(crate) failures: Vec<String>,
    pub(crate) mutants: usize,
}

impl Check {
    /// Holds `T` to the shape `def` with every seed (module doc).
    fn hold<T: Shape>(&mut self, def: &str) {
        let schema = compiled(&self.doc, def);
        let node = json!({ "$ref": format!("#/$defs/{def}") });
        for seed in 0..SEEDS {
            let mut rng = sample::Rng::new(seed);
            let value = sample::valid(&self.doc, &node, &mut rng);
            assert!(
                schema.matches(&value),
                "{def}: sample.rs made {value} the schema refuses: {:?}",
                schema.mismatches(&value)
            );
            self.takes::<T>(def, &schema, &value, seed);
            for (at, mutant) in mutants::mutants(&value) {
                self.mutants += 1;
                let (by_schema, by_rust) = (
                    schema.matches(&mutant),
                    serde_json::from_value::<T>(mutant.clone()).is_ok(),
                );
                let refined = REFINED
                    .iter()
                    .any(|(shape, place, _)| *shape == def && *place == at);
                if by_schema != by_rust && !(refined && by_schema) {
                    let says = |taken| if taken { "takes" } else { "refuses" };
                    self.failures.push(format!(
                        "{def} (seed {seed}, at {at:?}): the schema {} {mutant}, Rust {}",
                        says(by_schema),
                        says(by_rust)
                    ));
                }
            }
        }
        self.checked.insert(def.to_owned());
    }

    fn takes<T: Shape>(&mut self, def: &str, schema: &Schema, value: &Value, seed: u64) {
        let parsed = match serde_json::from_value::<T>(value.clone()) {
            Ok(parsed) => parsed,
            Err(error) => {
                return self.failures.push(format!(
                    "{def} (seed {seed}): Rust refuses {value}: {error}"
                ));
            }
        };
        let written = serde_json::to_value(&parsed).unwrap();
        let mismatches = schema.mismatches(&written);
        if !mismatches.is_empty() {
            self.failures.push(format!(
                "{def} (seed {seed}): Rust writes {written}: {mismatches:?}"
            ));
        }
        if !keeps(&written, value) {
            self.failures.push(format!(
                "{def} (seed {seed}): {value} is written back as {written}"
            ));
        }
        if serde_json::from_value::<T>(written).ok().as_ref() != Some(&parsed) {
            self.failures.push(format!(
                "{def} (seed {seed}): {value} does not read back the same"
            ));
        }
    }

    /// Holds a call's params and result to the shapes `x-methods.<side>` names for it.
    fn call<M: Call>(&mut self, side: &str) -> String {
        let entry = self.doc["x-methods"][side][M::NAME].clone();
        assert!(entry.is_object(), "x-methods.{side} has no {}", M::NAME);
        self.hold::<M::Params>(&def_named(&entry["request"]));
        self.hold::<M::Result>(&def_named(&entry["result"]));
        M::NAME.to_owned()
    }
}

impl Visit for Check {
    fn method<M: Call>(&mut self) {
        let name = self.call::<M>("agent");
        self.methods.push(name);
    }

    fn client_method<M: Call>(&mut self) {
        let name = self.call::<M>("client");
        self.client_methods.push(name);
    }

    fn notification<N: Notify>(&mut self) {
        let entry = self.doc["x-methods"]["client"][N::NAME].clone();
        assert!(entry.is_object(), "x-methods.client has no {}", N::NAME);
        self.hold::<N::Params>(&def_named(&entry["notification"]));
        self.notifications.push(N::NAME.to_owned());
    }

    fn meta<T: Shape>(&mut self, key: MetaKey, def: &'static str) {
        self.hold::<T>(def);
        self.meta.push((key.as_str().to_owned(), def.to_owned()));
    }

    fn shape<T: Shape>(&mut self, def: &'static str) {
        self.hold::<T>(def);
    }

    fn error<T: Shape>(&mut self, code: i32, def: &'static str) {
        self.hold::<T>(def);
        self.errors.push((code.to_string(), def.to_owned()));
    }
}
