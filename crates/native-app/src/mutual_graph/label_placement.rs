//! Label placement (`mutualFriendsLabelPlacement.ts`): each label goes on the
//! first of the right, left, below and above sides where it stays inside
//! the stage and touches neither a label already placed nor another node;
//! busier nodes (higher priority) choose first, and a label with no free
//! side is not shown.

use std::collections::HashMap;

/// `LabelSide`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelSide {
    Right,
    Left,
    Below,
    Above,
}

/// `LABEL_SIDES`: the order the sides are tried in.
const LABEL_SIDES: [LabelSide; 4] = [
    LabelSide::Right,
    LabelSide::Left,
    LabelSide::Below,
    LabelSide::Above,
];

/// `LabelPlacementNode`: a node on the stage (pixels) and the width of its label.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelPlacementNode {
    pub id: usize,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub label_width: f64,
    pub priority: f64,
}

/// The stage and the label metrics of a placement run.
#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    pub label_height: f64,
    pub margin: f64,
    pub gap: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct LabelBox {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// `labelBox`.
pub fn label_box(node: &LabelPlacementNode, side: LabelSide, height: f64, margin: f64) -> LabelBox {
    let offset = node.radius + margin;
    match side {
        LabelSide::Right | LabelSide::Left => {
            let left = if side == LabelSide::Right {
                node.x + offset
            } else {
                node.x - offset - node.label_width
            };
            LabelBox {
                left,
                right: left + node.label_width,
                top: node.y - height / 2.,
                bottom: node.y + height / 2.,
            }
        }
        LabelSide::Below | LabelSide::Above => {
            let top = if side == LabelSide::Below {
                node.y + offset
            } else {
                node.y - offset - height
            };
            LabelBox {
                left: node.x - node.label_width / 2.,
                right: node.x + node.label_width / 2.,
                top,
                bottom: top + height,
            }
        }
    }
}

fn boxes_overlap(a: &LabelBox, b: &LabelBox, gap: f64) -> bool {
    a.left < b.right + gap
        && b.left < a.right + gap
        && a.top < b.bottom + gap
        && b.top < a.bottom + gap
}

fn box_hits_circle(b: &LabelBox, node: &LabelPlacementNode, gap: f64) -> bool {
    let nearest_x = node.x.clamp(b.left, b.right);
    let nearest_y = node.y.clamp(b.top, b.bottom);
    let reach = node.radius + gap;
    (node.x - nearest_x).powi(2) + (node.y - nearest_y).powi(2) < reach * reach
}

/// `placeNodeLabels`: the side chosen for each node that gets a label.
pub fn place_node_labels(
    nodes: &[LabelPlacementNode],
    viewport: &Viewport,
) -> HashMap<usize, (LabelSide, LabelBox)> {
    let mut placements = HashMap::new();
    let mut placed: Vec<LabelBox> = Vec::new();
    let mut ordered: Vec<&LabelPlacementNode> = nodes.iter().collect();
    // Highest priority first, then by id (`localeCompare` of the ids).
    ordered.sort_by(|a, b| {
        b.priority
            .partial_cmp(&a.priority)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.id.cmp(&b.id))
    });
    for node in ordered {
        for side in LABEL_SIDES {
            let b = label_box(node, side, viewport.label_height, viewport.margin);
            if b.left < 0.
                || b.top < 0.
                || b.right > viewport.width
                || b.bottom > viewport.height
                || placed.iter().any(|p| boxes_overlap(&b, p, viewport.gap))
                || nodes
                    .iter()
                    .any(|other| other.id != node.id && box_hits_circle(&b, other, viewport.gap))
            {
                continue;
            }
            placements.insert(node.id, (side, b));
            placed.push(b);
            break;
        }
    }
    placements
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Viewport = Viewport {
        width: 400.,
        height: 300.,
        label_height: 14.,
        margin: 5.,
        gap: 2.,
    };

    fn node(id: usize, x: f64, y: f64, priority: f64) -> LabelPlacementNode {
        LabelPlacementNode {
            id,
            x,
            y,
            radius: 10.,
            label_width: 60.,
            priority,
        }
    }

    fn sides(nodes: &[LabelPlacementNode]) -> HashMap<usize, LabelSide> {
        place_node_labels(nodes, &VIEWPORT)
            .into_iter()
            .map(|(id, (side, _))| (id, side))
            .collect()
    }

    #[test]
    fn puts_a_lone_label_on_the_right() {
        assert_eq!(
            sides(&[node(0, 100., 100., 0.)]),
            HashMap::from([(0, LabelSide::Right)])
        );
    }

    #[test]
    fn moves_a_label_to_another_side_instead_of_covering_a_neighbour() {
        let placed = sides(&[node(0, 100., 100., 2.), node(1, 140., 100., 1.)]);
        assert_eq!(placed[&0], LabelSide::Left);
        assert_eq!(placed[&1], LabelSide::Right);
    }

    #[test]
    fn keeps_labels_inside_the_viewport() {
        assert_eq!(
            sides(&[node(0, 380., 150., 0.)]),
            HashMap::from([(0, LabelSide::Left)])
        );
    }

    #[test]
    fn hides_the_lower_priority_label_when_every_side_is_taken() {
        let crowded = [
            node(0, 200., 150., 5.),
            node(1, 240., 150., 0.),
            node(2, 160., 150., 0.),
            node(3, 200., 185., 0.),
            node(4, 200., 115., 0.),
        ];
        let placed = sides(&crowded);
        assert!(!placed.contains_key(&0));
        for id in 1..5 {
            assert!(placed.contains_key(&id));
        }
    }
}
