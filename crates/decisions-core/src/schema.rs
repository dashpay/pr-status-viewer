//! The JSON Schemas, generated from the types: `decision.schema.json` from
//! [`Decision`], `grading.schema.json` from [`GradingReport`], and
//! `filing.schema.json` from [`NewDecision`].
//!
//! The committed copies are in `schemas/` at the top of the repository. A
//! test fails when they differ from what this module generates. After
//! changing a type or a doc comment, regenerate them with:
//!
//! ```text
//! cargo run -p decisions-core --example write_schemas
//! ```
//!
//! The grading schema is what a grading agent is held to (it is passed to
//! `t3 thread start --output-schema`), so it is written in the narrow form
//! that the tools enforcing such schemas accept: every object is closed,
//! every property is required, and there are no numeric bounds, patterns
//! or formats. Those limits are stated in the descriptions, which the
//! agent reads, and checked when a report comes back
//! ([`GradingReport::problems`] and the types themselves).
//!
//! The filing schema is what an agent reads before it files a decision
//! with the command line tool, so the doc comments on [`NewDecision`] and
//! the types inside it are that agent's instructions too. It keeps its
//! bounds and patterns: nothing holds a model to it, a filing is checked
//! when it arrives ([`crate::validate::validate_filing`]).

use schemars::schema_for;
use serde_json::{Map, Value};

use crate::SCHEMA_VERSION;
use crate::decision::{Decision, DecisionOption};
use crate::edit::FieldChange;
use crate::filing::NewDecision;
use crate::grading::GradingReport;
use crate::link::NewLink;

/// The file name of the decision schema.
pub const DECISION_SCHEMA_FILE: &str = "decision.schema.json";
/// The file name of the grading schema.
pub const GRADING_SCHEMA_FILE: &str = "grading.schema.json";
/// The file name of the filing schema.
pub const FILING_SCHEMA_FILE: &str = "filing.schema.json";

/// Keywords the grading schema does without, because not every tool that
/// holds a model to a schema accepts them.
const NARROWED_AWAY: [&str; 9] = [
    "format",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "pattern",
    "minLength",
    "maxLength",
    "multipleOf",
];

/// The JSON Schema of a stored [`Decision`].
pub fn decision_schema() -> Value {
    let mut schema = schema_for!(Decision).to_value();
    set_title(&mut schema, "Decision");
    sorted(schema)
}

/// The JSON Schema a grading agent's answer must match: a
/// [`GradingReport`], in the narrow form described in this module.
pub fn grading_schema() -> Value {
    let mut schema = schema_for!(GradingReport).to_value();
    narrow(&mut schema);
    set_title(&mut schema, "Grading report");
    sorted(schema)
}

/// The JSON Schema of a filing: a [`NewDecision`], what a thread or a
/// person sends to put a decision in the register.
pub fn filing_schema() -> Value {
    let mut schema = schema_for!(NewDecision).to_value();
    describe_tags(&mut schema);
    set_title(&mut schema, "Filing");
    sorted(schema)
}

/// Gives a description to every property that only says which form of a
/// value this is (`kind`, `do`), so that no field of the schema is left
/// for its reader to guess at. Such a property holds one fixed word.
fn describe_tags(schema: &mut Value) {
    let Some(object) = schema.as_object_mut() else {
        return;
    };
    for (key, value) in object.iter_mut() {
        match key.as_str() {
            "properties" => {
                for property in value.as_object_mut().into_iter().flatten() {
                    let (_, property) = property;
                    let word = property
                        .get("const")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    match (word, property.as_object_mut()) {
                        (Some(word), Some(tag)) if !tag.contains_key("description") => {
                            tag.insert(
                                "description".to_owned(),
                                Value::String(format!(
                                    "Always `{word}`: it says which form this is."
                                )),
                            );
                        }
                        _ => describe_tags(property),
                    }
                }
            }
            "$defs" | "definitions" => {
                if let Some(schemas) = value.as_object_mut() {
                    schemas.values_mut().for_each(describe_tags);
                }
            }
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                if let Some(schemas) = value.as_array_mut() {
                    schemas.iter_mut().for_each(describe_tags);
                }
            }
            "items" | "additionalProperties" | "not" => describe_tags(value),
            _ => {}
        }
    }
}

/// The JSON Schema of a list of field changes, as `updateDecision` takes
/// them: `[{"field":"dueAt","value":null}]`. Not a committed file: a tool
/// that offers the call builds its own description from it.
pub fn field_changes_schema() -> Value {
    let mut schema = schema_for!(Vec<FieldChange>).to_value();
    describe_tags(&mut schema);
    set_title(&mut schema, "Field changes");
    sorted(schema)
}

/// The JSON Schema of one option, as `addOption` and `editOption` take
/// it. Not a committed file.
pub fn option_schema() -> Value {
    let mut schema = schema_for!(DecisionOption).to_value();
    set_title(&mut schema, "Option");
    sorted(schema)
}

/// The JSON Schema of one link, as `addLink` takes it. Not a committed
/// file.
pub fn link_schema() -> Value {
    let mut schema = schema_for!(NewLink).to_value();
    describe_tags(&mut schema);
    set_title(&mut schema, "Link");
    sorted(schema)
}

/// The schema files as `(file name, contents)`, exactly as committed:
/// indented JSON with sorted keys and a final newline.
pub fn files() -> [(&'static str, String); 3] {
    [
        (DECISION_SCHEMA_FILE, print(&decision_schema())),
        (GRADING_SCHEMA_FILE, print(&grading_schema())),
        (FILING_SCHEMA_FILE, print(&filing_schema())),
    ]
}

/// A schema as the text of its file: indented JSON with a final newline.
pub fn print(schema: &Value) -> String {
    // Writing a `Value` cannot fail: its keys are strings and it holds no
    // number that JSON cannot express. The fallback keeps this free of
    // panics all the same.
    let mut text = serde_json::to_string_pretty(schema).unwrap_or_else(|_| "{}".to_owned());
    text.push('\n');
    text
}

fn set_title(schema: &mut Value, name: &str) {
    if let Some(object) = schema.as_object_mut() {
        object.insert(
            "title".to_owned(),
            Value::String(format!("{name} (version {SCHEMA_VERSION})")),
        );
    }
}

/// Rebuilds the schema with the keys of every object in alphabetical
/// order, and `required` lists sorted too, so the output does not depend
/// on how `serde_json` happens to be built. Descriptions come from doc
/// comments, which are wrapped to fit the source; they are put back on one
/// line per paragraph here.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<(String, Value)> = object.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut rebuilt = Map::new();
            for (key, value) in entries {
                let value = match (key.as_str(), value) {
                    ("required", value) => sorted_strings(value),
                    ("description", Value::String(text)) => Value::String(unwrapped(&text)),
                    (_, value) => sorted(value),
                };
                rebuilt.insert(key, value);
            }
            Value::Object(rebuilt)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Joins the lines of each paragraph with a space. Paragraphs stay apart.
fn unwrapped(text: &str) -> String {
    text.split("\n\n")
        .map(|paragraph| {
            paragraph
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn sorted_strings(value: Value) -> Value {
    match value {
        Value::Array(mut items) if items.iter().all(Value::is_string) => {
            items.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            Value::Array(items)
        }
        other => sorted(other),
    }
}

/// Removes the keywords in [`NARROWED_AWAY`] from a schema and every
/// schema inside it. It walks only where schemas are, so a property that
/// happens to be named like a keyword is left alone.
fn narrow(schema: &mut Value) {
    let Some(object) = schema.as_object_mut() else {
        return;
    };
    for keyword in NARROWED_AWAY {
        object.remove(keyword);
    }
    for (key, value) in object.iter_mut() {
        match key.as_str() {
            "properties" | "$defs" | "definitions" => {
                if let Some(schemas) = value.as_object_mut() {
                    schemas.values_mut().for_each(narrow);
                }
            }
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                if let Some(schemas) = value.as_array_mut() {
                    schemas.iter_mut().for_each(narrow);
                }
            }
            "items" | "additionalProperties" | "not" => narrow(value),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::{decision, graded, report_for};

    /// Calls `visit` on a schema and on every schema inside it, with a
    /// path that says where it is.
    fn walk(schema: &Value, path: &str, visit: &mut dyn FnMut(&str, &Map<String, Value>)) {
        let Some(object) = schema.as_object() else {
            return;
        };
        visit(path, object);
        for (key, value) in object {
            match key.as_str() {
                "properties" | "$defs" => {
                    for (name, inner) in value.as_object().into_iter().flatten() {
                        walk(inner, &format!("{path}/{key}/{name}"), visit);
                    }
                }
                "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                    for (index, inner) in value.as_array().into_iter().flatten().enumerate() {
                        walk(inner, &format!("{path}/{key}/{index}"), visit);
                    }
                }
                "items" | "additionalProperties" => walk(value, &format!("{path}/{key}"), visit),
                _ => {}
            }
        }
    }

    fn property_names(schema: &Map<String, Value>) -> Vec<String> {
        let mut names: Vec<String> = schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    fn keys_of(value: &Value) -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    #[test]
    fn should_match_the_committed_schema_files() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas");
        for (name, generated) in files() {
            let path = format!("{folder}/{name}");
            let committed = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
                .replace("\r\n", "\n");
            assert!(
                committed == generated,
                "schemas/{name} is not what the crate generates. Regenerate it with:\n\
                 cargo run -p decisions-core --example write_schemas"
            );
        }
    }

    #[test]
    fn should_print_the_same_text_every_time_with_sorted_keys() {
        assert_eq!(files(), files());
        let text = print(&sorted(serde_json::json!({
            "b": 1,
            "a": {"z": true, "y": [{"d": 1, "c": 2}]},
            "required": ["q", "p"]
        })));
        assert_eq!(
            text,
            "{\n  \"a\": {\n    \"y\": [\n      {\n        \"c\": 2,\n        \"d\": 1\n      }\n    ],\n    \"z\": true\n  },\n  \"b\": 1,\n  \"required\": [\n    \"p\",\n    \"q\"\n  ]\n}\n"
        );
    }

    #[test]
    fn should_put_each_paragraph_of_a_description_on_one_line() {
        assert_eq!(
            unwrapped("One grade for every\noption.\n\nNo option\n  twice."),
            "One grade for every option.\n\nNo option twice."
        );
        let schema = grading_schema();
        assert_eq!(
            schema["properties"]["grades"]["description"],
            "One grade for every option: each option of the decision, and each option you add in `addedOptions`. No option twice, none left out."
        );
        assert_eq!(
            schema["$defs"]["OptionId"]["description"],
            "The id of an option within its decision: short, such as `A`. 1 to 12 letters, digits, `_` or `-`."
        );
    }

    #[test]
    fn should_carry_the_schema_version_in_the_titles() {
        assert_eq!(
            decision_schema()["title"],
            format!("Decision (version {SCHEMA_VERSION})")
        );
        assert_eq!(
            grading_schema()["title"],
            format!("Grading report (version {SCHEMA_VERSION})")
        );
    }

    #[test]
    fn should_close_every_object_of_the_grading_schema_and_require_every_property() {
        let schema = grading_schema();
        let mut objects = 0;
        walk(&schema, "#", &mut |path, object| {
            if !object.contains_key("properties") {
                return;
            }
            objects += 1;
            assert_eq!(
                object.get("additionalProperties"),
                Some(&Value::Bool(false)),
                "{path} takes unknown fields"
            );
            let required: Vec<String> = object
                .get("required")
                .and_then(Value::as_array)
                .map(|names| {
                    names
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            assert_eq!(required, property_names(object), "{path}");
        });
        // The report itself, and the six kinds of object inside it.
        assert_eq!(objects, 7);
    }

    #[test]
    fn should_keep_the_grading_schema_to_what_every_tool_accepts() {
        let schema = grading_schema();
        walk(&schema, "#", &mut |path, object| {
            for keyword in NARROWED_AWAY {
                assert!(!object.contains_key(keyword), "{path} has {keyword}");
            }
            for keyword in ["oneOf", "allOf", "not", "if", "patternProperties"] {
                assert!(!object.contains_key(keyword), "{path} has {keyword}");
            }
            // No "string or null": every value is always given.
            assert!(
                !object.get("type").is_some_and(Value::is_array),
                "{path} has a list of types"
            );
            assert!(!object.contains_key("anyOf"), "{path} has anyOf");
        });
    }

    #[test]
    fn should_describe_every_field_of_the_grading_schema() {
        let schema = grading_schema();
        assert!(
            schema["description"]
                .as_str()
                .is_some_and(|text| text.contains("read-only")),
            "the report's own description is the agent's brief"
        );
        let mut fields = 0;
        walk(&schema, "#", &mut |path, object| {
            let Some(properties) = object.get("properties").and_then(Value::as_object) else {
                return;
            };
            for (name, property) in properties {
                fields += 1;
                let description = property["description"].as_str().unwrap_or_default();
                assert!(
                    description.len() >= 20,
                    "{path}/properties/{name} has no real description"
                );
                assert!(
                    !description.contains('\u{2014}'),
                    "{path}/properties/{name} has an em dash"
                );
            }
        });
        assert!(fields >= 30, "only {fields} fields were found");
    }

    #[test]
    fn should_keep_the_grading_schema_self_contained() {
        let schema = grading_schema();
        let defined: Vec<String> = schema["$defs"]
            .as_object()
            .map(|defs| defs.keys().cloned().collect())
            .unwrap_or_default();
        let text = print(&schema);
        let mut references = 0;
        for piece in text.split("\"$ref\": \"").skip(1) {
            let target = piece.split('"').next().unwrap_or_default();
            let name = target
                .strip_prefix("#/$defs/")
                .unwrap_or_else(|| panic!("{target} points outside the file"));
            assert!(
                defined.contains(&name.to_owned()),
                "{target} is not defined"
            );
            references += 1;
        }
        assert!(references > 0);
        assert_eq!(schema["type"], "object");
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
    }

    #[test]
    fn should_write_enums_of_the_grading_schema_as_plain_lists() {
        let schema = grading_schema();
        assert_eq!(
            schema["$defs"]["Level"]["enum"],
            serde_json::json!(["critical", "high", "medium", "low"])
        );
        assert_eq!(
            schema["$defs"]["Confidence"]["enum"],
            serde_json::json!(["low", "medium", "high"])
        );
        assert_eq!(
            schema["$defs"]["OptionEffort"]["enum"],
            serde_json::json!(["none", "small", "medium", "large"])
        );
        assert_eq!(
            schema["$defs"]["Scores"]["properties"]["safety"]["type"],
            "integer"
        );
    }

    #[test]
    fn should_agree_with_serde_on_the_fields_of_a_report() {
        let schema = grading_schema();
        let report = serde_json::to_value(report_for(&decision(1))).unwrap();
        assert_eq!(
            keys_of(&report),
            property_names(schema.as_object().unwrap())
        );
        assert_eq!(
            keys_of(&report["grades"][0]),
            property_names(schema["$defs"]["OptionGrade"].as_object().unwrap())
        );
        assert_eq!(
            keys_of(&report["grades"][0]["scores"]),
            property_names(schema["$defs"]["Scores"].as_object().unwrap())
        );
        assert_eq!(
            keys_of(&report["pick"]),
            property_names(schema["$defs"]["Pick"].as_object().unwrap())
        );
        assert_eq!(
            keys_of(&report["verified"][0]),
            property_names(schema["$defs"]["VerifiedFact"].as_object().unwrap())
        );
    }

    #[test]
    fn should_agree_with_serde_on_the_fields_of_a_decision() {
        let schema = decision_schema();
        let record = serde_json::to_value(graded(decision(1))).unwrap();
        assert_eq!(
            keys_of(&record),
            property_names(schema.as_object().unwrap())
        );
        assert_eq!(
            keys_of(&record["options"][0]),
            property_names(schema["$defs"]["DecisionOption"].as_object().unwrap())
        );
        assert_eq!(
            keys_of(&record["grading"]),
            property_names(schema["$defs"]["Grading"].as_object().unwrap())
        );
        // Names that only camelCase renaming of variant fields produces.
        let text = print(&schema);
        for name in [
            "\"returnTo\"",
            "\"nextStep\"",
            "\"t3Project\"",
            "\"whyItMatters\"",
        ] {
            assert!(text.contains(name), "{name} is missing");
        }
        assert!(!text.contains("return_to"));
        assert!(!text.contains("next_step"));
    }

    #[test]
    fn should_describe_every_field_of_the_filing_schema() {
        let schema = filing_schema();
        assert_eq!(
            schema["title"],
            format!("Filing (version {SCHEMA_VERSION})")
        );
        assert!(
            schema["description"]
                .as_str()
                .is_some_and(|text| text.contains("filed")),
            "the filing's own description says what it is"
        );
        let mut fields = 0;
        walk(&schema, "#", &mut |path, object| {
            let Some(properties) = object.get("properties").and_then(Value::as_object) else {
                return;
            };
            for (name, property) in properties {
                fields += 1;
                let description = property["description"].as_str().unwrap_or_default();
                assert!(
                    description.len() >= 8,
                    "{path}/properties/{name} has no description"
                );
                assert!(
                    !description.contains('\u{2014}'),
                    "{path}/properties/{name} has an em dash"
                );
            }
        });
        assert!(fields >= 40, "only {fields} fields were found");
        assert_eq!(
            schema["$defs"]["Effect"]["oneOf"][0]["properties"]["do"]["description"],
            "Always `skip`: it says which form this is."
        );
    }

    #[test]
    fn should_agree_with_serde_on_the_fields_of_a_filing() {
        let schema = filing_schema();
        let filing = serde_json::to_value(crate::testing::filing()).unwrap();
        assert_eq!(
            keys_of(&filing),
            property_names(schema.as_object().unwrap())
        );
        assert_eq!(
            keys_of(&filing["options"][0]),
            property_names(schema["$defs"]["DecisionOption"].as_object().unwrap())
        );
        // What a filing must hold, and what it may leave out.
        let required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(required, vec!["options", "question", "whyItMatters"]);
        // A filing has nothing a store gives.
        for given_by_the_store in ["id", "status", "version", "filedBy", "createdAt"] {
            assert!(
                schema["properties"].get(given_by_the_store).is_none(),
                "{given_by_the_store}"
            );
        }
        assert_eq!(
            schema["$defs"]["Visibility"]["oneOf"]
                .as_array()
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn should_describe_what_a_tool_sends_to_change_a_decision() {
        let changes = field_changes_schema();
        assert_eq!(changes["type"], "array");
        let text = print(&changes);
        for field in [
            "question",
            "whyItMatters",
            "decider",
            "project",
            "area",
            "cannotBeUndone",
            "authorPick",
            "linkedDecisions",
            "readAt",
            "dueAt",
            "level",
        ] {
            assert!(
                text.contains(&format!("\"const\": \"{field}\"")),
                "{field} is missing"
            );
        }
        // What the schema says is what serde reads.
        let example = serde_json::json!([
            {"field": "question", "value": "Which host?"},
            {"field": "dueAt", "value": null}
        ]);
        assert!(serde_json::from_value::<Vec<FieldChange>>(example).is_ok());

        let option = option_schema();
        assert_eq!(
            keys_of(&serde_json::to_value(crate::testing::option("A")).unwrap()),
            property_names(option.as_object().unwrap())
        );
        let link = link_schema();
        assert_eq!(
            property_names(link.as_object().unwrap()),
            vec!["direction", "onChoice", "target"]
        );
        for schema in [&changes, &option, &link] {
            assert_eq!(
                schema["$schema"],
                "https://json-schema.org/draft/2020-12/schema"
            );
        }
    }

    #[test]
    fn should_keep_the_bounds_in_the_decision_schema() {
        // Only the grading schema is narrowed.
        let schema = decision_schema();
        assert_eq!(
            schema["$defs"]["DecisionId"]["pattern"],
            "^[DL]-[1-9][0-9]*$"
        );
        assert_eq!(
            schema["$defs"]["Scores"]["properties"]["fit"]["maximum"],
            10
        );
    }

    #[test]
    fn should_leave_a_property_named_like_a_keyword_alone() {
        let mut schema = serde_json::json!({
            "type": "object",
            "properties": {
                "format": {"type": "string", "pattern": "x", "minLength": 2},
                "pattern": {"type": "integer", "minimum": 0, "format": "uint8"}
            },
            "$defs": {"N": {"type": "integer", "maximum": 10}},
            "items": {"type": "number", "multipleOf": 2}
        });
        narrow(&mut schema);
        assert_eq!(
            schema,
            serde_json::json!({
                "type": "object",
                "properties": {
                    "format": {"type": "string"},
                    "pattern": {"type": "integer"}
                },
                "$defs": {"N": {"type": "integer"}},
                "items": {"type": "number"}
            })
        );
    }
}
