use super::*;
use catalog::{Catalog, one_or_many};

/// Look up and validate the full dependency graph before starting even one
/// child. Leaves precede parents. Shared prerequisites are run once.
#[derive(Clone, Debug)]
pub(super) struct Node {
    pub index: usize,
    pub after: Vec<usize>,
}
#[derive(Default, Clone, Debug)]
pub(super) struct Graph {
    pub nodes: Vec<Node>,
}
impl Graph {
    pub fn prepare(catalog: &Catalog, root: usize) -> Result<Self, String> {
        let mut result = Self::default();
        result.visit(catalog, root, &[], &mut HashSet::new())?;
        Ok(result)
    }
    fn visit(
        &mut self,
        catalog: &Catalog,
        index: usize,
        required: &[usize],
        trail: &mut HashSet<usize>,
    ) -> Result<usize, String> {
        if let Some(i) = self.nodes.iter().position(|n| n.index == index) {
            return Ok(i);
        }
        let task = &catalog.tasks[index];
        if !trail.insert(index) {
            return Err(format!("Circular task dependency at '{}'.", task.label));
        }
        if trail.len() > 64 || self.nodes.len() > 1000 {
            return Err("The task dependency graph is too large.".into());
        }
        let sequence = task.raw["dependsOrder"] == "sequence";
        let mut after = required.to_vec();
        let mut gate = required.to_vec();
        for dep in one_or_many(&task.raw["dependsOn"]) {
            let number = catalog.lookup(dep, &task.root)?;
            let child = self.visit(catalog, number, &gate, trail)?;
            after.push(child);
            if sequence && !gate.contains(&child) {
                gate.push(child);
            }
        }
        trail.remove(&index);
        after.sort_unstable();
        after.dedup();
        self.nodes.push(Node { index, after });
        Ok(self.nodes.len() - 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Waiting,
    Running(u64),
    Complete(u32),
    Skipped,
}
impl Status {
    fn failed(self) -> bool {
        matches!(self, Self::Skipped | Self::Complete(1..))
    }
    fn pending(self) -> bool {
        matches!(self, Self::Waiting | Self::Running(_))
    }
}
pub(super) struct Step {
    pub after: Vec<usize>,
    pub invocation: Option<Invocation>,
    pub status: Status,
}
pub(super) struct Job {
    pub id: u64,
    pub label: String,
    pub key: String,
    pub steps: Vec<Step>,
    pub last: Option<u64>,
    pub background: Vec<u64>,
}
impl Job {
    pub fn new(
        id: u64,
        label: String,
        key: String,
        graph: Graph,
        calls: Vec<Option<Invocation>>,
    ) -> Self {
        let steps = graph
            .nodes
            .into_iter()
            .zip(calls)
            .map(|(node, invocation)| Step {
                after: node.after,
                invocation,
                status: Status::Waiting,
            })
            .collect();
        Self {
            id,
            label,
            key,
            steps,
            last: None,
            background: vec![],
        }
    }
    pub fn done(&self) -> Option<bool> {
        if self.steps.iter().any(|s| s.status.pending()) {
            None
        } else {
            Some(!self.steps.iter().any(|s| s.status.failed()))
        }
    }
    pub fn running(&self) -> impl Iterator<Item = u64> + '_ {
        self.steps
            .iter()
            .filter_map(|step| {
                if let Status::Running(id) = step.status {
                    Some(id)
                } else {
                    None
                }
            })
            .chain(self.background.iter().copied())
    }
    pub fn runnable(&mut self) -> Vec<usize> {
        let mut ready = Vec::new();
        for i in 0..self.steps.len() {
            let step = &self.steps[i];
            if step.status != Status::Waiting {
                continue;
            }
            if step.after.iter().any(|&j| self.steps[j].status.failed()) {
                self.steps[i].status = Status::Skipped;
            } else if step
                .after
                .iter()
                .all(|&j| self.steps[j].status == Status::Complete(0))
            {
                if step.invocation.is_none() {
                    self.steps[i].status = Status::Complete(0);
                } else {
                    ready.push(i);
                }
            }
        }
        ready
    }
}
