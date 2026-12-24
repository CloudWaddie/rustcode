//! Lay out a topological Git log. Each open column identifies a pending
//! parent, so a merge creates a new path and a common ancestor joins it.
use super::repository::read;
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Edge {
    pub from: usize,
    pub to: usize,
    pub color: usize,
}

#[derive(Clone, Debug, Default)]
pub(in crate::app) struct Node {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub refs: String,
    pub lane: usize,
    pub color: usize,
    pub width: usize,
    pub edges: Vec<Edge>,
}

pub(super) fn load(
    root: &Path,
    filter: history::Filter,
    upstream: &str,
    limit: usize,
) -> Vec<Node> {
    let count = format!("-{limit}");
    let mut args = vec![
        "log",
        "--topo-order",
        count.as_str(),
        "--decorate=short",
        "--format=%H%x00%P%x00%an%x00%as%x00%s%x00%D",
        "HEAD",
    ];
    match filter {
        history::Filter::Auto if !upstream.is_empty() => args.push("@{upstream}"),
        history::Filter::All => args.extend(["--branches", "--remotes", "--tags"]),
        _ => {}
    }
    let raw = match read(root, &args) {
        Ok(raw) => raw,
        Err(_) if args.last() == Some(&"@{upstream}") => {
            args.pop();
            read(root, &args).unwrap_or_default()
        }
        Err(_) => return vec![],
    };
    parse(&raw)
}

fn parse(raw: &[u8]) -> Vec<Node> {
    let mut lanes: Vec<(String, usize)> = Vec::new();
    let mut color = 0;
    let mut out = Vec::new();
    for record in raw.split(|&b| b == b'\n') {
        let text = String::from_utf8_lossy(record);
        let fields = text.splitn(6, '\0').collect::<Vec<_>>();
        let &[id, parents, author, date, subject, refs] = fields.as_slice() else {
            continue;
        };
        let lane = if let Some(i) = lanes.iter().position(|(next, _)| next == id) {
            i
        } else {
            lanes.push((id.to_owned(), color));
            color += 1;
            lanes.len() - 1
        };
        let mut node = Node {
            hash: id.into(),
            parents: parents
                .split_ascii_whitespace()
                .map(str::to_owned)
                .collect(),
            author: author.into(),
            date: date.into(),
            subject: subject.into(),
            refs: refs.into(),
            lane,
            color: lanes[lane].1,
            width: lanes.len(),
            edges: vec![],
        };
        let old = lanes.clone();
        lanes.remove(lane);
        // Keep an earlier lane's color when the first parent already
        // appears in another pending column.
        for (i, parent) in node.parents.iter().enumerate() {
            if let Some((_, track)) = lanes.iter_mut().find(|(h, _)| h == parent) {
                if i == 0 {
                    *track = (*track).min(node.color);
                }
                continue;
            }
            if i == 0 {
                lanes.insert(lane, (parent.clone(), node.color));
            } else {
                lanes.push((parent.clone(), color));
                color += 1;
            }
        }
        for (from, (hash, track)) in old.iter().enumerate() {
            if from == lane {
                continue;
            }
            if let Some(to) = lanes.iter().position(|(h, _)| h == hash) {
                node.edges.push(Edge {
                    from,
                    to,
                    color: *track,
                });
            }
        }
        for (i, parent) in node.parents.iter().enumerate() {
            if let Some(to) = lanes.iter().position(|(hash, _)| hash == parent) {
                node.edges.push(Edge {
                    from: lane,
                    to,
                    color: if i == 0 { node.color } else { lanes[to].1 },
                });
            }
        }
        node.width = node.width.max(lanes.len());
        out.push(node);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_tracks_both_parents_and_joins_their_common_ancestor() {
        let raw = "d\0b c\0Ada\02026-01-02\0Merge\0HEAD -> main\nc\0a\0Ada\02026-01-02\0Feature\0side\nb\0a\0Bob\02026-01-01\0Base\0\na\0\0Bob\02026-01-01\0Initial\0\n";
        let graph = parse(raw.as_bytes());
        assert_eq!(
            graph.iter().map(|n| n.lane).collect::<Vec<_>>(),
            [0, 1, 0, 0]
        );
        assert_eq!(graph[0].edges.len(), 2);
        assert_eq!(graph[2].edges.len(), 2);
        assert!(graph[2].edges.iter().all(|e| e.to == 0));
        assert!(graph[3].edges.is_empty());
        assert_eq!(graph[3].color, graph[0].color);
    }
}
