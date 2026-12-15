//! Places a ticket graph in layers from left to right: a ticket sits one layer after everything that blocks it or
//! contains it, and the tickets of a layer are ordered to keep linked tickets close. Tickets with no link at all are
//! packed in a grid after the linked ones instead of stacking in one long first column.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{RelationKind, TicketGraph};

const ORDERING_PASSES: usize = 4;

fn orders(kind: RelationKind) -> bool {
    matches!(kind, RelationKind::Blocks | RelationKind::Subtask)
}

/// The layer of each ticket: 0 for tickets nothing blocks or contains, otherwise one more than the deepest ticket
/// before it. Links in a cycle are ignored once they would push a ticket past the number of tickets.
pub fn layers(graph: &TicketGraph) -> HashMap<String, u32> {
    let mut layer: HashMap<String, u32> = graph.nodes.iter().map(|node| (node.id.clone(), 0)).collect();
    let limit = u32::try_from(graph.nodes.len()).unwrap_or(u32::MAX);
    let ordering: Vec<_> = graph.edges.iter().filter(|edge| orders(edge.kind)).collect();
    for _ in 0..graph.nodes.len() {
        let mut changed = false;
        for edge in &ordering {
            let wanted = layer.get(&edge.from).copied().unwrap_or(0).saturating_add(1);
            if let Some(current) = layer.get_mut(&edge.to) {
                if wanted > *current && wanted < limit {
                    *current = wanted;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    layer
}

/// How many rows a grid of `loose` unlinked tickets gets: as tall as the linked part, but at least square.
pub fn loose_rows(loose: usize, linked_rows: usize) -> usize {
    let square = (1..=loose).find(|side| side * side >= loose).unwrap_or(0);
    linked_rows.max(square).max(1)
}

/// Sets each node's layer and row.
pub fn place(graph: &mut TicketGraph) {
    let mut layer = layers(graph);
    let linked: HashSet<&str> = graph.edges.iter().flat_map(|edge| [edge.from.as_str(), edge.to.as_str()]).collect();
    let loose: Vec<String> = graph.nodes.iter().filter(|node| !linked.contains(node.id.as_str())).map(|node| node.id.clone()).collect();
    let mut columns: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for node in graph.nodes.iter().filter(|node| linked.contains(node.id.as_str())) {
        columns.entry(layer.get(&node.id).copied().unwrap_or(0)).or_default().push(node.id.clone());
    }
    let neighbours: Vec<(&str, &str)> = graph.edges.iter().map(|edge| (edge.from.as_str(), edge.to.as_str())).collect();
    let mut row: HashMap<String, f64> = HashMap::new();
    for ids in columns.values() {
        for (index, id) in ids.iter().enumerate() {
            row.insert(id.clone(), index as f64);
        }
    }
    for _ in 0..ORDERING_PASSES {
        for ids in columns.values_mut() {
            let mut keyed: Vec<(f64, String)> = ids
                .iter()
                .map(|id| {
                    let linked: Vec<f64> = neighbours.iter().filter_map(|(from, to)| if from == id { row.get(*to) } else if to == id { row.get(*from) } else { None }).copied().collect();
                    let own = row.get(id).copied().unwrap_or(0.0);
                    let key = if linked.is_empty() { own } else { linked.iter().sum::<f64>() / linked.len() as f64 };
                    (key, id.clone())
                })
                .collect();
            keyed.sort_by(|left, right| left.0.total_cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
            *ids = keyed.into_iter().map(|(_, id)| id).collect();
            for (index, id) in ids.iter().enumerate() {
                row.insert(id.clone(), index as f64);
            }
        }
    }
    let first_loose_layer = columns.keys().next_back().map_or(0, |last| last.saturating_add(1));
    let per_column = loose_rows(loose.len(), columns.values().map(Vec::len).max().unwrap_or(0));
    for (index, id) in loose.iter().enumerate() {
        let column = first_loose_layer.saturating_add(u32::try_from(index / per_column).unwrap_or(u32::MAX));
        layer.insert(id.clone(), column);
        columns.entry(column).or_default().push(id.clone());
    }
    let rows: HashMap<&String, u32> = columns.values().flat_map(|ids| ids.iter().enumerate().map(|(index, id)| (id, u32::try_from(index).unwrap_or(u32::MAX)))).collect();
    for node in &mut graph.nodes {
        node.layer = layer.get(&node.id).copied().unwrap_or(0);
        node.row = rows.get(&node.id).copied().unwrap_or(0);
    }
    graph.nodes.sort_by_key(|node| (node.layer, node.row));
}
