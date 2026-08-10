use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    DerivationEdgeId, EventId, LineageNodeId, SchemaRef, Sha256Digest, Timestamp, TraceEventId,
    TraceRef,
};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRange {
    pub start_code_point: u64,
    pub end_code_point: u64,
}

impl TextRange {
    pub fn new(
        start_code_point: u64,
        end_code_point: u64,
        content_code_point_length: u64,
    ) -> Result<Self, TextRangeError> {
        let range = Self {
            start_code_point,
            end_code_point,
        };
        range.validate(content_code_point_length)?;
        Ok(range)
    }

    pub fn validate(self, content_code_point_length: u64) -> Result<(), TextRangeError> {
        if self.start_code_point >= self.end_code_point {
            return Err(TextRangeError::EmptyOrReversed {
                start: self.start_code_point,
                end: self.end_code_point,
            });
        }
        if self.end_code_point > content_code_point_length {
            return Err(TextRangeError::OutOfBounds {
                end: self.end_code_point,
                content_length: content_code_point_length,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Error, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextRangeError {
    #[error("text range [{start}, {end}) is empty or reversed")]
    EmptyOrReversed { start: u64, end: u64 },
    #[error("text range end {end} exceeds content length {content_length}")]
    OutOfBounds { end: u64, content_length: u64 },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineageNodeKind {
    CapturedSource,
    InputContribution,
    MessageRevision,
    TranscriptRevision,
    ModelGeneration,
    ToolObservation,
    ComputationResult,
    ContextRevision,
    IntermediateArtifact,
    DeliverableArtifact,
    HumanEdit,
    ResolvedResource,
    RuntimeFact,
}

impl LineageNodeKind {
    #[must_use]
    pub const fn may_be_root(&self) -> bool {
        matches!(
            self,
            Self::CapturedSource
                | Self::ContextRevision
                | Self::ResolvedResource
                | Self::RuntimeFact
        )
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineageNode {
    pub node_id: LineageNodeId,
    pub kind: LineageNodeKind,
    pub subject_ref: TraceRef,
    pub content_hash: Sha256Digest,
    pub content_code_point_length: Option<u64>,
    pub schema_ref: Option<SchemaRef>,
    pub producer_trace_event_id: Option<TraceEventId>,
    pub created_by_event_id: EventId,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivationRelation {
    DerivedFrom,
    ExtractedFrom,
    TransformedFrom,
    SummarizedFrom,
    CombinedFrom,
    QuotedFrom,
    TranscribedFrom,
    EditedFrom,
    SynthesizedFrom,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredPath {
    pub segments: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRegion {
    pub x_micros: u64,
    pub y_micros: u64,
    pub width_micros: u64,
    pub height_micros: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemporalRange {
    pub start_millis: u64,
    pub end_millis: u64,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum LineageSelector {
    Whole,
    Text(TextRange),
    Structured(StructuredPath),
    Media(MediaRegion),
    Temporal(TemporalRange),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineageMapping {
    pub child_selector: LineageSelector,
    pub parent_selector: LineageSelector,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivationEdge {
    pub edge_id: DerivationEdgeId,
    pub child_node_id: LineageNodeId,
    pub parent_node_id: LineageNodeId,
    pub relation: DerivationRelation,
    pub mappings: Vec<LineageMapping>,
    pub producer_trace_event_id: TraceEventId,
    pub created_by_event_id: EventId,
}
