//! The visual traversal of the split tree defines Ctrl+1, Ctrl+2 etc.
//! Leaves carry no indices. Inserting a child only changes the leaf order.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::app) enum Axis {
    Columns,
    Rows,
}
impl Axis {
    fn flip(self) -> Self {
        match self {
            Self::Columns => Self::Rows,
            Self::Rows => Self::Columns,
        }
    }
    fn start(self, r: Rect) -> f32 {
        match self {
            Self::Columns => r.left(),
            Self::Rows => r.top(),
        }
    }
    fn len(self, r: Rect) -> f32 {
        match self {
            Self::Columns => r.width(),
            Self::Rows => r.height(),
        }
    }
    fn sub(self, mut r: Rect, start: f32, end: f32) -> Rect {
        match self {
            Self::Columns => {
                r.min.x = start;
                r.max.x = end;
            }
            Self::Rows => {
                r.min.y = start;
                r.max.y = end;
            }
        }
        r
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Direction {
    Left,
    Right,
    Up,
    Down,
}
impl Direction {
    fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Columns,
            _ => Axis::Rows,
        }
    }
    pub(super) fn before(self) -> bool {
        matches!(self, Self::Left | Self::Up)
    }
    pub(super) fn parse(id: &str) -> Self {
        match id.rsplit('-').next() {
            Some("up") => Self::Up,
            Some("left") => Self::Left,
            Some("down") => Self::Down,
            _ => Self::Right,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub(in crate::app) enum Tree {
    #[default]
    Leaf,
    Split {
        axis: Axis,
        children: Vec<Tree>,
        weights: Vec<f32>,
    },
}

#[derive(Debug)]
pub(super) struct Sash {
    pub axis: Axis,
    pub path: Vec<usize>,
    pub index: usize,
    pub line: Rect,
    pub before: Rect,
    pub after: Rect,
    pub minimum: [f32; 2],
}
impl Sash {
    pub fn pos(&self) -> f32 {
        self.axis.start(self.line)
    }
    pub fn hit_rect(&self) -> Rect {
        self.line.expand2(match self.axis {
            Axis::Columns => Vec2::new(3., 0.),
            Axis::Rows => Vec2::new(0., 3.),
        })
    }
    pub fn value(&self, pt: Pos2) -> f32 {
        match self.axis {
            Axis::Columns => pt.x,
            Axis::Rows => pt.y,
        }
    }
    pub fn cursor(&self) -> egui::CursorIcon {
        match self.axis {
            Axis::Columns => egui::CursorIcon::ResizeHorizontal,
            Axis::Rows => egui::CursorIcon::ResizeVertical,
        }
    }
    pub fn linked(&self, other: &Self) -> bool {
        self.axis == other.axis
            && (self.pos() - other.pos()).abs() < 1.
            && (self.axis.start(self.before) - self.axis.start(other.before)).abs() < 1.
            && (self.axis.len(self.after) - self.axis.len(other.after)).abs() < 1.
    }
}
#[derive(Default)]
pub(super) struct Layout {
    pub groups: Vec<Rect>,
    pub sashes: Vec<Sash>,
}

impl Tree {
    fn split(axis: Axis, children: Vec<Self>) -> Self {
        let weights = vec![1.; children.len()];
        Self::Split {
            axis,
            children,
            weights,
        }
    }
    pub(super) fn row(rows: bool, n: usize) -> Self {
        if n < 2 {
            return Self::Leaf;
        }
        Self::split(
            if rows { Axis::Rows } else { Axis::Columns },
            vec![Self::Leaf; n],
        )
    }
    pub(super) fn pair(rows: bool, ratio: f32) -> Self {
        Self::Split {
            axis: if rows { Axis::Rows } else { Axis::Columns },
            children: vec![Self::Leaf; 2],
            weights: vec![ratio, 1. - ratio],
        }
    }
    pub(super) fn preset(which: &str) -> Self {
        match which {
            "columns" => Self::row(false, 2),
            "rows" => Self::row(true, 2),
            "three-columns" => Self::row(false, 3),
            "three-rows" => Self::row(true, 3),
            "grid" => Self::split(Axis::Columns, vec![Self::row(true, 2); 2]),
            "rows-right" => Self::split(Axis::Columns, vec![Self::Leaf, Self::row(true, 2)]),
            "columns-bottom" => Self::split(Axis::Rows, vec![Self::Leaf, Self::row(false, 2)]),
            _ => Self::Leaf,
        }
    }
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Leaf => true,
            Self::Split {
                children, weights, ..
            } => {
                children.len() > 1
                    && children.len() == weights.len()
                    && weights
                        .iter()
                        .all(|w| w.is_finite() && *w > 0. && *w <= 100000.)
                    && children.iter().all(Self::valid)
            }
        }
    }
    pub(super) fn count(&self) -> usize {
        match self {
            Self::Leaf => 1,
            Self::Split { children, .. } => children.iter().map(Self::count).sum(),
        }
    }
    pub(in crate::app) fn rows(&self) -> bool {
        matches!(
            self,
            Self::Split {
                axis: Axis::Rows,
                ..
            }
        )
    }
    pub(in crate::app) fn ratio(&self) -> f32 {
        match self {
            Self::Leaf => 0.5,
            Self::Split { weights, .. } => weights[0] / weights.iter().sum::<f32>(),
        }
    }
    pub(super) fn insert(&mut self, mut at: usize, d: Direction) {
        let Self::Split {
            axis,
            children,
            weights,
        } = self
        else {
            *self = Self::row(d.axis() == Axis::Rows, 2);
            return;
        };
        for (i, child) in children.iter_mut().enumerate() {
            let n = child.count();
            if at < n {
                if n == 1 && d.axis() == *axis {
                    children.insert(i + usize::from(!d.before()), Self::Leaf);
                    *weights = vec![1.; children.len()];
                } else {
                    child.insert(at, d);
                }
                return;
            }
            at -= n;
        }
    }
    pub(super) fn remove(&mut self, mut at: usize) {
        let Self::Split {
            children, weights, ..
        } = self
        else {
            return;
        };
        for i in 0..children.len() {
            let n = children[i].count();
            if at < n {
                if n == 1 {
                    children.remove(i);
                    weights.remove(i);
                    if children.len() == 1 {
                        *self = children.pop().unwrap();
                    }
                } else {
                    children[i].remove(at);
                }
                return;
            }
            at -= n;
        }
    }
    pub(super) fn transpose(&mut self) {
        if let Self::Split { axis, children, .. } = self {
            *axis = axis.flip();
            children.iter_mut().for_each(Self::transpose);
        }
    }
    pub(in crate::app) fn even(&mut self) {
        if let Self::Split {
            weights, children, ..
        } = self
        {
            weights.fill(1.);
            children.iter_mut().for_each(Self::even);
        }
    }
    fn minimum(&self, dir: Axis) -> f32 {
        match self {
            Self::Leaf => {
                if dir == Axis::Columns {
                    220.
                } else {
                    70.
                }
            }
            Self::Split { axis, children, .. } => {
                let sizes = children.iter().map(|c| c.minimum(dir));
                if *axis == dir {
                    sizes.sum()
                } else {
                    sizes.fold(0., f32::max)
                }
            }
        }
    }
    pub(super) fn min_width(&self) -> f32 {
        self.minimum(Axis::Columns)
    }
    pub(super) fn layout(&self, rect: Rect) -> Layout {
        let mut layout = Layout::default();
        self.visit(&mut layout, &mut Vec::new(), rect);
        layout
    }
    fn visit(&self, layout: &mut Layout, path: &mut Vec<usize>, rect: Rect) {
        let Self::Split {
            axis,
            children,
            weights,
        } = self
        else {
            layout.groups.push(rect);
            return;
        };
        let min = children
            .iter()
            .map(|child| child.minimum(*axis))
            .collect::<Vec<_>>();
        let total = axis.len(rect);
        let sizes = allocate(total, weights, &min);
        let mut edge = axis.start(rect);
        let mut last = rect;
        for (i, child) in children.iter().enumerate() {
            let start = edge.round();
            edge += sizes[i];
            let part = axis.sub(rect, start, edge.round());
            if i > 0 {
                layout.sashes.push(Sash {
                    axis: *axis,
                    path: path.clone(),
                    index: i,
                    line: axis.sub(rect, start, start),
                    before: last,
                    after: part,
                    minimum: [min[i - 1], min[i]],
                });
            }
            path.push(i);
            child.visit(layout, path, part);
            path.pop();
            last = part;
        }
    }
    pub(super) fn resize(&mut self, sash: &Sash, desired: Option<f32>) {
        let mut current = self;
        for &i in &sash.path {
            let Self::Split { children, .. } = current else {
                return;
            };
            current = &mut children[i];
        }
        let Self::Split { weights, .. } = current else {
            return;
        };
        let start = sash.axis.start(sash.before);
        let length = sash.axis.len(sash.before) + sash.axis.len(sash.after);
        let [a, b] = sash.minimum;
        if length <= a + b {
            return;
        }
        let pixels = desired
            .map_or(length * 0.5, |x| x - start)
            .clamp(a, length - b);
        let i = sash.index;
        let change = weights[i - 1] + weights[i];
        weights[i - 1] = change * pixels / length;
        weights[i] = change - weights[i - 1];
    }
    pub(super) fn neighbor(&self, index: usize, d: Direction, recency: &[usize]) -> Option<usize> {
        // A boundary can abut several groups. Prefer the last active one.
        let rects = self
            .layout(Rect::from_min_size(Pos2::ZERO, Vec2::splat(10000.)))
            .groups;
        let rect = rects.get(index).copied()?;
        let axis = d.axis();
        let cross = axis.flip();
        let edge = |r| axis.start(r) + axis.len(r);
        recency.iter().copied().chain(0..rects.len()).find(|&i| {
            let Some(&other) = rects.get(i) else {
                return false;
            };
            let (a, b) = if d.before() {
                (other, rect)
            } else {
                (rect, other)
            };
            edge(a) == axis.start(b)
                && cross.start(a) < cross.start(b) + cross.len(b)
                && cross.start(b) < cross.start(a) + cross.len(a)
        })
    }
}

/// Keep the requested proportions through window resizes. Consume the
/// minimum sizes first only for panes that would otherwise be undersized.
fn allocate(total: f32, weights: &[f32], min: &[f32]) -> Vec<f32> {
    let required = min.iter().sum::<f32>();
    if total <= required {
        return min.iter().map(|m| total * m / required).collect();
    }
    let mut remaining = total;
    let mut result = vec![0.; weights.len()];
    loop {
        let weight = weights
            .iter()
            .zip(&result)
            .filter_map(|(w, &s)| (s == 0.).then_some(w))
            .sum::<f32>();
        if weight <= 0. {
            break;
        }
        let scale = remaining / weight;
        let mut constrained = false;
        for i in 0..weights.len() {
            if result[i] == 0. && weights[i] * scale < min[i] {
                remaining -= min[i];
                result[i] = min[i];
                constrained = true;
            }
        }
        if !constrained {
            for (s, w) in result.iter_mut().zip(weights) {
                if *s == 0. {
                    *s = *w * scale;
                }
            }
            break;
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use Direction::*;
    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(77., 53.), Vec2::new(1003., 801.))
    }
    fn check(tree: &Tree) {
        assert!(tree.valid());
        let restored: Tree = serde_json::from_str(&serde_json::to_string(tree).unwrap()).unwrap();
        for r in [
            rect(),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(417., 309.)),
        ] {
            let layout = restored.layout(r);
            assert_eq!(layout.groups.len(), tree.count());
            assert_eq!(layout.sashes.len() + 1, tree.count());
            assert_eq!(layout.groups.iter().map(Rect::area).sum::<f32>(), r.area());
            for (i, a) in layout.groups.iter().enumerate() {
                assert!(a.is_positive());
                for b in layout.groups.iter().skip(i + 1) {
                    assert!(!a.intersect(*b).is_positive());
                }
            }
        }
    }
    #[test]
    fn group_numbers_follow_column_major_grid() {
        let mut t = Tree::preset("grid");
        assert_eq!(t.neighbor(0, Right, &[]), Some(2));
        assert_eq!(t.neighbor(0, Down, &[]), Some(1));
        assert_eq!(t.neighbor(2, Left, &[]), Some(0));
        assert_eq!(t.neighbor(3, Up, &[]), Some(2));
        assert_eq!(t.neighbor(3, Right, &[]), None);
        t.transpose();
        assert_eq!(t.neighbor(0, Right, &[]), Some(1));
        assert_eq!(t.neighbor(0, Down, &[]), Some(2));
    }
    #[test]
    fn directional_focus_uses_last_active_neighbor() {
        let tree = Tree::preset("rows-right");
        assert_eq!(tree.neighbor(0, Right, &[0, 2, 1]), Some(2));
        assert_eq!(tree.neighbor(0, Right, &[0, 1, 2]), Some(1));
        assert_eq!(tree.neighbor(2, Up, &[0, 2, 1]), Some(1));
        assert_eq!(tree.neighbor(2, Left, &[0, 2, 1]), Some(0));
    }
    #[test]
    fn nested_insert_remove_and_flip_preserve_space() {
        for preset in [
            "rows",
            "columns",
            "three-rows",
            "three-columns",
            "grid",
            "rows-right",
            "columns-bottom",
            "single",
        ] {
            let base = Tree::preset(preset);
            check(&base);
            for direction in [Left, Down, Up, Right] {
                for at in 0..base.count() {
                    let mut tree = base.clone();
                    tree.insert(at, direction);
                    assert_eq!(tree.count(), base.count() + 1);
                    check(&tree);
                    tree.transpose();
                    check(&tree);
                    for remove in 0..tree.count() {
                        let mut pruned = tree.clone();
                        pruned.remove(remove);
                        assert_eq!(pruned.count(), base.count());
                        check(&pruned);
                    }
                }
            }
        }
    }
    #[test]
    fn divider_clamps_resets_and_restores_ratio() {
        let mut tree = Tree::preset("columns");
        let layout = tree.layout(rect());
        tree.resize(&layout.sashes[0], Some(88.));
        assert_eq!(tree.layout(rect()).groups[0].width(), 220.);
        assert!(tree.ratio() < 0.22);
        let smaller = Rect::from_min_size(Pos2::ZERO, Vec2::new(300., 300.));
        assert_eq!(tree.layout(smaller).groups[0].width(), 150.);
        assert_eq!(tree.layout(rect()).groups[0].width(), 220.);
        tree.resize(&layout.sashes[0], None);
        assert_eq!(tree.ratio(), 0.5);
    }
    #[test]
    fn invalid_saved_layout_is_rejected() {
        for weights in [
            vec![],
            vec![1.],
            vec![1., 0.],
            vec![1., f32::INFINITY],
            vec![-1., 1.],
        ] {
            let bad = Tree::Split {
                axis: Axis::Rows,
                children: vec![Tree::Leaf; 2],
                weights,
            };
            assert!(!bad.valid());
        }
    }
}
// Public editor layouts alternate split orientation at each level and
// express group sizes as fractions of the containing group.
impl Tree {
    pub(super) fn from_api(layout: &serde_json::Value) -> Option<Self> {
        fn split(
            value: &serde_json::Value,
            axis: Axis,
            depth: u32,
            remaining: &mut usize,
        ) -> Option<Tree> {
            if depth > 16 || !value.is_object() {
                return None;
            }
            let Some(entries) = value.get("groups") else {
                *remaining = remaining.checked_sub(1)?;
                return Some(Tree::Leaf);
            };
            let entries = entries.as_array()?;
            if entries.is_empty() || entries.len() > *remaining {
                return None;
            }
            let mut children = Vec::new();
            let mut weights = Vec::new();
            for entry in entries {
                children.push(split(entry, axis.flip(), depth + 1, remaining)?);
                let default = 1. / entries.len() as f64;
                weights.push(if let Some(size) = entry.get("size") {
                    size.as_f64()?
                } else {
                    default
                } as f32);
            }
            if children.len() == 1 {
                return children.pop();
            }
            Some(Tree::Split {
                axis,
                children,
                weights,
            })
        }
        let axis = match layout.get("orientation").map_or(Some(0), |v| v.as_u64())? {
            0 => Axis::Columns,
            1 => Axis::Rows,
            _ => return None,
        };
        layout.get("groups")?;
        let tree = split(layout, axis, 0, &mut 64)?;
        tree.valid().then_some(tree)
    }
    pub(in crate::app) fn api_layout(&self) -> serde_json::Value {
        use serde_json::json;
        fn group(tree: &Tree, size: f32) -> serde_json::Value {
            let mut value = json!({"size":size});
            if let Tree::Split {
                children, weights, ..
            } = tree
            {
                let total: f32 = weights.iter().sum();
                value["groups"] = serde_json::Value::Array(
                    children
                        .iter()
                        .zip(weights)
                        .map(|(child, w)| group(child, w / total))
                        .collect(),
                );
            }
            value
        }
        let mut root = group(self, 1.);
        if !self.rows() && root.get("groups").is_none() {
            return json!({"orientation":0,"groups":[{"size":1}]});
        }
        root.as_object_mut().unwrap().remove("size");
        root["orientation"] = json!(u8::from(self.rows()));
        root
    }
}

#[test]
fn public_layout_round_trip_and_validation() {
    use serde_json::json;
    let tree = Tree::from_api(
        &json!({"orientation":1,"groups":[{"size":0.25},{"size":0.75,"groups":[{},{}]}]}),
    )
    .unwrap();
    assert!(tree.rows());
    assert_eq!(tree.count(), 3);
    let exported = tree.api_layout();
    assert_eq!(exported["groups"][0]["size"], 0.25);
    assert_eq!(exported["groups"][1]["groups"][1]["size"], 0.5);
    assert_eq!(Tree::from_api(&exported).unwrap().api_layout(), exported);
    for bad in [
        json!({}),
        json!({"groups":[]}),
        json!({"groups":[{},{"size":-1}]}),
        json!({"orientation":2,"groups":[{}]}),
    ] {
        assert!(Tree::from_api(&bad).is_none());
    }
}
