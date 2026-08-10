use std::collections::{BTreeMap, BTreeSet};

use arcwise_contracts::{
    DerivationEdge, DerivationEdgeId, DomainEvent, EventEnvelope, EventId, LineageNode,
    LineageNodeId, LineageSelector,
};
use thiserror::Error;

#[derive(Clone, Debug, Default)]
pub struct LineageGraph {
    nodes: BTreeMap<LineageNodeId, LineageNode>,
    edges: BTreeMap<DerivationEdgeId, DerivationEdge>,
    parents: BTreeMap<LineageNodeId, Vec<LineageNodeId>>,
}

impl LineageGraph {
    pub fn apply_batch(
        &mut self,
        nodes: Vec<LineageNode>,
        edges: Vec<DerivationEdge>,
    ) -> Result<(), LineageError> {
        let mut staged = self.clone();
        staged.insert_nodes(nodes)?;
        staged.insert_edges(edges)?;
        staged.validate_graph()?;
        *self = staged;
        Ok(())
    }

    pub fn apply_event_batch(&mut self, events: &[EventEnvelope]) -> Result<(), LineageError> {
        let mut staged = self.clone();
        for event in events {
            match &event.event {
                DomainEvent::LineageNodeCreated(node) => {
                    if node.created_by_event_id != event.event_id {
                        return Err(LineageError::CreationEventMismatch {
                            resource_event_id: node.created_by_event_id.clone(),
                            envelope_event_id: event.event_id.clone(),
                        });
                    }
                    staged.insert_nodes(vec![node.clone()])?;
                }
                DomainEvent::DerivationEdgeCreated(edge) => {
                    if edge.created_by_event_id != event.event_id {
                        return Err(LineageError::CreationEventMismatch {
                            resource_event_id: edge.created_by_event_id.clone(),
                            envelope_event_id: event.event_id.clone(),
                        });
                    }
                    staged.insert_edges(vec![edge.clone()])?;
                }
                _ => {}
            }
        }
        staged.validate_graph()?;
        *self = staged;
        Ok(())
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn contains_node(&self, node_id: &LineageNodeId) -> bool {
        self.nodes.contains_key(node_id)
    }

    pub fn validate_publication(&self, node_id: &LineageNodeId) -> Result<(), LineageError> {
        self.validate_graph()?;
        let node = self
            .nodes
            .get(node_id)
            .ok_or_else(|| LineageError::UnknownNode(node_id.clone()))?;
        let content_length = node
            .content_code_point_length
            .ok_or_else(|| LineageError::MissingContentLength(node_id.clone()))?;
        if content_length == 0 {
            return Err(LineageError::EmptyPublishedContent(node_id.clone()));
        }

        let mut ranges = Vec::new();
        for edge in self
            .edges
            .values()
            .filter(|edge| &edge.child_node_id == node_id)
        {
            for mapping in &edge.mappings {
                match mapping.child_selector {
                    LineageSelector::Whole => return Ok(()),
                    LineageSelector::Text(range) => {
                        range
                            .validate(content_length)
                            .map_err(|_| LineageError::InvalidSelector(node_id.clone()))?;
                        ranges.push(range);
                    }
                    LineageSelector::Structured(_)
                    | LineageSelector::Media(_)
                    | LineageSelector::Temporal(_) => {}
                }
            }
        }
        ranges.sort_by_key(|range| (range.start_code_point, range.end_code_point));

        let mut covered_until = 0;
        for range in ranges {
            if range.start_code_point > covered_until {
                return Err(LineageError::CoverageGap {
                    node_id: node_id.clone(),
                    start: covered_until,
                    end: range.start_code_point,
                });
            }
            covered_until = covered_until.max(range.end_code_point);
        }
        if covered_until < content_length {
            return Err(LineageError::CoverageGap {
                node_id: node_id.clone(),
                start: covered_until,
                end: content_length,
            });
        }
        Ok(())
    }

    fn insert_nodes(&mut self, nodes: Vec<LineageNode>) -> Result<(), LineageError> {
        for node in nodes {
            if let Some(existing) = self.nodes.get(&node.node_id) {
                if existing != &node {
                    return Err(LineageError::NodeConflict(node.node_id));
                }
                continue;
            }
            self.nodes.insert(node.node_id.clone(), node);
        }
        Ok(())
    }

    fn insert_edges(&mut self, edges: Vec<DerivationEdge>) -> Result<(), LineageError> {
        for edge in edges {
            if edge.child_node_id == edge.parent_node_id {
                return Err(LineageError::SelfEdge(edge.child_node_id));
            }
            let child = self
                .nodes
                .get(&edge.child_node_id)
                .ok_or_else(|| LineageError::UnknownNode(edge.child_node_id.clone()))?;
            let parent = self
                .nodes
                .get(&edge.parent_node_id)
                .ok_or_else(|| LineageError::UnknownParent(edge.parent_node_id.clone()))?;
            if edge.mappings.is_empty() {
                return Err(LineageError::MissingMapping(edge.edge_id));
            }
            validate_mappings(child, parent, &edge)?;
            if let Some(existing) = self.edges.get(&edge.edge_id) {
                if existing != &edge {
                    return Err(LineageError::EdgeConflict(edge.edge_id));
                }
                continue;
            }
            self.parents
                .entry(edge.child_node_id.clone())
                .or_default()
                .push(edge.parent_node_id.clone());
            self.edges.insert(edge.edge_id.clone(), edge);
        }
        Ok(())
    }

    fn validate_graph(&self) -> Result<(), LineageError> {
        for (node_id, node) in &self.nodes {
            let has_parent = self
                .parents
                .get(node_id)
                .is_some_and(|parents| !parents.is_empty());
            if !has_parent && !node.kind.may_be_root() {
                return Err(LineageError::InvalidRoot(node_id.clone()));
            }
        }

        let mut visiting = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for node_id in self.nodes.keys() {
            visit(node_id, &self.parents, &mut visiting, &mut visited)?;
        }
        Ok(())
    }
}

fn validate_mappings(
    child: &LineageNode,
    parent: &LineageNode,
    edge: &DerivationEdge,
) -> Result<(), LineageError> {
    for mapping in &edge.mappings {
        validate_selector(&mapping.child_selector, child)?;
        validate_selector(&mapping.parent_selector, parent)?;
    }
    Ok(())
}

fn validate_selector(selector: &LineageSelector, node: &LineageNode) -> Result<(), LineageError> {
    match selector {
        LineageSelector::Whole => Ok(()),
        LineageSelector::Text(range) => {
            let length = node
                .content_code_point_length
                .ok_or_else(|| LineageError::MissingContentLength(node.node_id.clone()))?;
            range
                .validate(length)
                .map_err(|_| LineageError::InvalidSelector(node.node_id.clone()))
        }
        LineageSelector::Structured(path) if path.segments.is_empty() => {
            Err(LineageError::InvalidSelector(node.node_id.clone()))
        }
        LineageSelector::Media(region) if region.width_micros == 0 || region.height_micros == 0 => {
            Err(LineageError::InvalidSelector(node.node_id.clone()))
        }
        LineageSelector::Temporal(range) if range.start_millis >= range.end_millis => {
            Err(LineageError::InvalidSelector(node.node_id.clone()))
        }
        LineageSelector::Structured(_)
        | LineageSelector::Media(_)
        | LineageSelector::Temporal(_) => Ok(()),
    }
}

fn visit(
    node_id: &LineageNodeId,
    parents: &BTreeMap<LineageNodeId, Vec<LineageNodeId>>,
    visiting: &mut BTreeSet<LineageNodeId>,
    visited: &mut BTreeSet<LineageNodeId>,
) -> Result<(), LineageError> {
    if visited.contains(node_id) {
        return Ok(());
    }
    if !visiting.insert(node_id.clone()) {
        return Err(LineageError::Cycle(node_id.clone()));
    }
    if let Some(node_parents) = parents.get(node_id) {
        for parent_id in node_parents {
            visit(parent_id, parents, visiting, visited)?;
        }
    }
    visiting.remove(node_id);
    visited.insert(node_id.clone());
    Ok(())
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LineageError {
    #[error("lineage node {0} is unknown")]
    UnknownNode(LineageNodeId),
    #[error("lineage parent {0} is unknown")]
    UnknownParent(LineageNodeId),
    #[error("lineage node {0} cannot derive from itself")]
    SelfEdge(LineageNodeId),
    #[error(
        "lineage resource creation event {resource_event_id} does not match envelope {envelope_event_id}"
    )]
    CreationEventMismatch {
        resource_event_id: EventId,
        envelope_event_id: EventId,
    },
    #[error("lineage contains a cycle at {0}")]
    Cycle(LineageNodeId),
    #[error("lineage node {0} conflicts with an existing immutable node")]
    NodeConflict(LineageNodeId),
    #[error("lineage edge {0} conflicts with an existing immutable edge")]
    EdgeConflict(DerivationEdgeId),
    #[error("lineage edge {0} has no mappings")]
    MissingMapping(DerivationEdgeId),
    #[error("lineage selector is invalid for node {0}")]
    InvalidSelector(LineageNodeId),
    #[error("lineage node {0} requires a derivation parent")]
    InvalidRoot(LineageNodeId),
    #[error("lineage node {0} has no text content length")]
    MissingContentLength(LineageNodeId),
    #[error("published text node {0} is empty")]
    EmptyPublishedContent(LineageNodeId),
    #[error("lineage node {node_id} has an origin coverage gap [{start}, {end})")]
    CoverageGap {
        node_id: LineageNodeId,
        start: u64,
        end: u64,
    },
}
