//! sangdb-core extraction note (2026-09-20): sangdb's `Lorelake` struct (this crate's
//! lib.rs) uses four types from bedrock's `src/ontology/` — `RowKey`, `OntologyEvent`,
//! `CountStat` (all from `ontology/store/mod.rs`) and `Relationship` (from
//! `ontology/foundry.rs`, which needs `Property`/`PropertyValue` from `ontology/mod.rs`).
//!
//! `bedrock::ontology` as a whole is ~18.7k lines of agent-orchestration/reflection/civic/
//! trust-safety tooling — explicitly the kind of thing this extraction is trying to keep
//! OUT of a database-server dependency cone. These six types are vendored here verbatim,
//! standalone, because they are genuinely just data (a type alias, two enums, two structs,
//! one Monoid impl, one hand-written AsTerm impl) with no further dependency beyond
//! hashtrinity/serde, both already sangdb-core dependencies — confirmed by tracing each
//! one's own imports before vendoring, not assumed.

use hashtrinity::codec::syntax::{AsTerm, Atom, SyntaxTerm, SyntaxError, field, field_num, field_str, term_str};
use hashtrinity::Monoid;
use serde::{Deserialize, Serialize};

// ── from bedrock/src/ontology/store/mod.rs ──────────────────────────────────────────────

/// Row key is a namespaced pair: `(kind, id)` so a single `Table` stores every ontology
/// record. Examples: `("object_type", "airport")`, `("link_type", "located_at")`.
pub type RowKey = (String, String);

/// is the *positional* one, written for `Path<(A, B)>` route extraction: it encodes each pair as
/// `Bu([("0", k), ("1", v)])`, so the parameter list becomes a 4th of two-field objects with
/// numeric placeholder keys. The parameters are a keyed relation, so the hand-written form
/// encodes them as the `B/U` face they already are — one `Bu` of key→value — which is smaller
/// and reads as itself on every surface. Everything else here is exactly the derive's own
/// externally-tagged enum encoding.
#[derive(Clone, Debug, PartialEq)]
pub enum OntologyEvent {
    /// A source was ingested and an entity extracted.
    Extracted {
        source_id: String,
        schema_id: String,
        entity_id: String,
        extracted_at: String,
    },
    /// A link was inferred or asserted between two entities.
    Linked {
        relationship_id: String,
        from_entity_id: String,
        to_entity_id: String,
    },
    /// An action type was invoked.
    ActionInvoked {
        action_type_id: String,
        user_id: String,
        parameters: Vec<(String, String)>,
    },
    /// A workflow step completed.
    StepCompleted {
        workflow_id: String,
        step_id: String,
    },
    /// A stored row or edge was overwritten — carries the value it had *before* the write, so
    /// "what did (kind, id) look like at time T" is a replay of `RowChanged` events for that key
    /// up to a cutoff, without a second copy-on-write store. Emitted only on an actual overwrite
    /// (`kind`/`id` already had a value) — a first write has no "previous" to name.
    RowChanged {
        kind: String,
        id: String,
        previous: SyntaxTerm,
        at: i64,
    },
}

/// Externally tagged, exactly as `#[derive(hashtrinity::Term)]` encodes an enum
/// (`Bu([(variant_name, payload)])`) — hand-written only because of the `Vec<(String, String)>`
/// the derive cannot classify. See the type's doc comment.
impl AsTerm for OntologyEvent {
    fn to_term(&self) -> SyntaxTerm {
        fn s(v: &str) -> SyntaxTerm {
            SyntaxTerm::B(Atom::Str(v.to_string()))
        }
        let (tag, payload) = match self {
            OntologyEvent::Extracted {
                source_id,
                schema_id,
                entity_id,
                extracted_at,
            } => (
                "Extracted",
                SyntaxTerm::Bu(vec![
                    ("source_id".into(), s(source_id)),
                    ("schema_id".into(), s(schema_id)),
                    ("entity_id".into(), s(entity_id)),
                    ("extracted_at".into(), s(extracted_at)),
                ]),
            ),
            OntologyEvent::Linked {
                relationship_id,
                from_entity_id,
                to_entity_id,
            } => (
                "Linked",
                SyntaxTerm::Bu(vec![
                    ("relationship_id".into(), s(relationship_id)),
                    ("from_entity_id".into(), s(from_entity_id)),
                    ("to_entity_id".into(), s(to_entity_id)),
                ]),
            ),
            OntologyEvent::ActionInvoked {
                action_type_id,
                user_id,
                parameters,
            } => (
                "ActionInvoked",
                SyntaxTerm::Bu(vec![
                    ("action_type_id".into(), s(action_type_id)),
                    ("user_id".into(), s(user_id)),
                    (
                        "parameters".into(),
                        // the pair list IS the B/U face — a keyed relation, not a 4th of 4ths
                        SyntaxTerm::Bu(
                            parameters
                                .iter()
                                .map(|(k, v)| (k.clone(), s(v)))
                                .collect::<Vec<_>>(),
                        ),
                    ),
                ]),
            ),
            OntologyEvent::StepCompleted {
                workflow_id,
                step_id,
            } => (
                "StepCompleted",
                SyntaxTerm::Bu(vec![
                    ("workflow_id".into(), s(workflow_id)),
                    ("step_id".into(), s(step_id)),
                ]),
            ),
            OntologyEvent::RowChanged {
                kind,
                id,
                previous,
                at,
            } => (
                "RowChanged",
                SyntaxTerm::Bu(vec![
                    ("kind".into(), s(kind)),
                    ("id".into(), s(id)),
                    ("previous".into(), previous.clone()),
                    ("at".into(), SyntaxTerm::B(Atom::Num(at.to_string()))),
                ]),
            ),
        };
        SyntaxTerm::Bu(vec![(tag.to_string(), payload)])
    }

    fn from_term(term: &SyntaxTerm) -> Result<Self, SyntaxError> {
        let SyntaxTerm::Bu(outer) = term else {
            return Err(SyntaxError::new("ontology event must be a B/U object"));
        };
        let [(tag, payload)] = outer.as_slice() else {
            return Err(SyntaxError::new(
                "ontology event must carry exactly one variant tag",
            ));
        };
        let SyntaxTerm::Bu(f) = payload else {
            return Err(SyntaxError::new("variant payload must be a B/U object"));
        };
        let g = |k: &str| field_str(f, k).map(str::to_string);
        match tag.as_str() {
            "Extracted" => Ok(OntologyEvent::Extracted {
                source_id: g("source_id")?,
                schema_id: g("schema_id")?,
                entity_id: g("entity_id")?,
                extracted_at: g("extracted_at")?,
            }),
            "Linked" => Ok(OntologyEvent::Linked {
                relationship_id: g("relationship_id")?,
                from_entity_id: g("from_entity_id")?,
                to_entity_id: g("to_entity_id")?,
            }),
            "ActionInvoked" => Ok(OntologyEvent::ActionInvoked {
                action_type_id: g("action_type_id")?,
                user_id: g("user_id")?,
                parameters: match field(f, "parameters") {
                    Some(SyntaxTerm::Bu(ps)) => ps
                        .iter()
                        .map(|(k, v)| Ok((k.clone(), term_str(v)?.to_string())))
                        .collect::<Result<Vec<_>, SyntaxError>>()?,
                    Some(SyntaxTerm::Nb) | None => Vec::new(),
                    Some(_) => return Err(SyntaxError::new("parameters must be a B/U object")),
                },
            }),
            "StepCompleted" => Ok(OntologyEvent::StepCompleted {
                workflow_id: g("workflow_id")?,
                step_id: g("step_id")?,
            }),
            "RowChanged" => Ok(OntologyEvent::RowChanged {
                kind: g("kind")?,
                id: g("id")?,
                previous: field(f, "previous")
                    .ok_or_else(|| SyntaxError::new("missing field previous"))?
                    .clone(),
                at: field_num(f, "at")?
                    .parse()
                    .map_err(|_| SyntaxError::new("at must be an integer"))?,
            }),
            other => Err(SyntaxError::new(format!("unknown event variant {other}"))),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CountStat {
    /// Running sum of folded values.
    pub sum: f64,
    /// Running sum of squared folded values — enables variance estimation.
    pub sum_sq: f64,
    /// Number of observations folded in.
    pub n: i64,
}

impl Monoid for CountStat {
    fn identity() -> CountStat {
        CountStat {
            sum: 0.0,
            sum_sq: 0.0,
            n: 0,
        }
    }
    fn combine(self, other: CountStat) -> CountStat {
        CountStat {
            sum: self.sum + other.sum,
            sum_sq: self.sum_sq + other.sum_sq,
            n: self.n + other.n,
        }
    }
}

// ── from bedrock/src/ontology/mod.rs ─────────────────────────────────────────────────────


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, hashtrinity::Term)]
#[serde(rename_all = "snake_case")]
pub enum PropertyValue {
    String(String),
    Number(f64),
    Boolean(bool),
    Date(String),
    Url(String),
    Email(String),
    Phone(String),
    Text(String),
    Enum(String),
    Object(Vec<Property>),
    Array(Vec<PropertyValue>),
    Null,
}

impl PropertyValue {
    pub fn as_string(&self) -> Option<&str> {
        match self {
            PropertyValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[PropertyValue]> {
        match self {
            PropertyValue::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object_properties(&self) -> Option<&[Property]> {
        match self {
            PropertyValue::Object(p) => Some(p),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, PropertyValue::Null)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, hashtrinity::Term)]
pub struct Property {
    pub name: String,
    pub value: PropertyValue,
}

impl Property {
    pub fn new(name: impl Into<String>, value: PropertyValue) -> Self {
        Property {
            name: name.into(),
            value,
        }
    }
}

// ── from bedrock/src/ontology/foundry.rs ─────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Relationship {
    pub relationship_id: String,
    pub from_entity_id: String,
    pub to_entity_id: String,
    pub relationship_type: String,
    pub properties: Vec<Property>,
}

impl Relationship {
    /// Construct an edge using the already-canonical subject IDs of its endpoints.
    /// Identity normalization belongs to `Entity::canonical`; edges only connect subjects.
    pub fn new(
        relationship_id: impl Into<String>,
        from_entity_id: impl Into<String>,
        to_entity_id: impl Into<String>,
        relationship_type: impl Into<String>,
        properties: Vec<Property>,
    ) -> Self {
        Self {
            relationship_id: relationship_id.into(),
            from_entity_id: from_entity_id.into(),
            to_entity_id: to_entity_id.into(),
            relationship_type: relationship_type.into(),
            properties,
        }
    }
}
