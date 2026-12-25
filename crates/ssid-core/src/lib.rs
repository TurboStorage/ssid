//! The report a VLO parser fills in: each value with where it came from.

use serde::{Deserialize, Serialize};

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    Standard,
    ToolText,
    ToolBinary,
    Native,
    Catalog,
    Derived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObservationState {
    Observed,
    Reported,
    Inferred,
    Conflict,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnknownReason {
    Locked,
    Unsupported,
    Filtered,
    Partial,
    Malformed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub observation_id: String,
    pub artifact_id: String,
    pub line_span: Option<(usize, usize)>,
    pub byte_range: Option<(u64, u64)>,
    pub original_value: String,
    pub unit: Option<String>,
    pub scope: String,
    pub method: Method,
    pub parser_version: String,
    pub rule_id: String,
    pub state: ObservationState,
    pub unknown_reason: Option<UnknownReason>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriveReport {
    pub schema_version: u32,
    pub report_id: String,
    pub capture_id: String,
    pub controller: Option<String>,
    pub controller_firmware: Option<String>,
    pub channels: Option<u32>,
    pub ces_per_channel: Option<u32>,
    pub dies_per_ce: Option<u32>,
    pub derived_die_count: Option<u32>,
    pub nand_id_hex: Option<String>,
    pub nand_id_length: Option<usize>,
    pub observations: Vec<Observation>,
    pub limitations: Vec<String>,
    pub quarantined: bool,
}

impl DriveReport {
    pub fn empty(capture_id: String) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            report_id: uuid::Uuid::new_v4().to_string(),
            capture_id,
            controller: None,
            controller_firmware: None,
            channels: None,
            ces_per_channel: None,
            dies_per_ce: None,
            derived_die_count: None,
            nand_id_hex: None,
            nand_id_length: None,
            observations: Vec::new(),
            limitations: Vec::new(),
            quarantined: false,
        }
    }
}
