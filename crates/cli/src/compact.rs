//! Schema 2 borrows the validated fields shared with the verbose report.
use serde::Serialize;

use crate::v1::{Certainty, Coverage, Executor, OpKind, Report, TargetPath};

#[derive(Serialize)]
pub(crate) struct Summary<'a> {
    schema_version: u32,
    pub coverage: &'a Coverage,
    pub operations: Vec<Effect<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown_units: Vec<&'a str>,
}

#[derive(Serialize)]
pub(crate) struct Effect<'a> {
    pub op: &'a OpKind,
    #[serde(flatten)]
    pub destination: Destination<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executor: Option<&'a Executor<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certainty: Option<&'a Certainty>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Destination<'a> {
    Exact { path: &'a str },
    Other { target: &'a TargetPath<'a> },
}

pub(crate) fn summarize<'a>(report: &'a Report<'_>) -> Summary<'a> {
    Summary {
        schema_version: 2,
        coverage: &report.coverage,
        operations: report
            .operations
            .iter()
            .map(|operation| Effect {
                op: &operation.op,
                destination: match &operation.target {
                    TargetPath::Exact { path } => Destination::Exact { path },
                    target => Destination::Other { target },
                },
                executor: match &operation.executor {
                    Executor::Local => None,
                    other => Some(other),
                },
                certainty: match &operation.certainty {
                    Certainty::Exact => None,
                    other => Some(other),
                },
            })
            .collect(),
        unknown_units: report
            .unknown_units
            .iter()
            .map(|unit| unit.program)
            .collect(),
    }
}
