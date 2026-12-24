//! Terminal groups are independent of editor groups. Group navigation
//! remembers the last focused pane in each group.
use super::*;

fn wrap(index: usize, length: usize, next: bool) -> usize {
    (index + if next { 1 } else { length - 1 }) % length
}

impl Deck {
    pub(in crate::app) fn split_active(&self, current: usize) -> bool {
        self.members(current).len() > 1
    }

    pub(super) fn remember(&mut self, index: usize) {
        if let Some(s) = self.sessions.get(index) {
            self.last_active.insert(s.group, s.id);
        }
    }

    fn focus_target(&self, index: usize, next: bool, pane: bool) -> Option<usize> {
        let group = self.members(index);
        if group.is_empty() {
            return None;
        }
        if pane {
            return Some(group.start + wrap(index - group.start, group.len(), next));
        }
        let neighbor = if next {
            group.end % self.count()
        } else {
            wrap(group.start, self.count(), false)
        };
        let range = self.members(neighbor);
        if range == group {
            return Some(index);
        }
        let id = self.last_active.get(&self.sessions[neighbor].group);
        let target = id.and_then(|id| range.clone().find(|&i| self.sessions[i].id == *id));
        Some(target.unwrap_or(range.start))
    }

    fn separate(&mut self, at: usize) -> Option<usize> {
        let members = self.members(at);
        if members.len() < 2 {
            return None;
        }
        let mut session = self.sessions.remove(at);
        self.split_ratios.remove(&session.group);
        self.last_active.remove(&session.group);
        session.group = self.next_id();
        let dest = members.end - 1;
        self.sessions.insert(dest, session);
        Some(dest)
    }

    fn join(&mut self, index: usize, id: u64) -> Option<usize> {
        let other = self.sessions.iter().position(|s| s.id == id)?;
        let dest = self.sessions.get(index)?.group;
        if self.sessions[other].group == dest {
            return None;
        }
        let mut session = self.sessions.remove(other);
        self.last_active.remove(&session.group);
        self.split_ratios.remove(&session.group);
        self.split_ratios.remove(&dest);
        let end = self.members(index - usize::from(other < index)).end;
        session.group = dest;
        self.sessions.insert(end, session);
        Some(end)
    }

    // Fractions refer to the entire group width, not to the left neighbor.
    pub(super) fn boundaries(&self, id: u64, count: usize, width: f32) -> Vec<f32> {
        let mut points = vec![0.];
        let min = (64. / width.max(1.)).min(1. / count as f32);
        let saved = self
            .split_ratios
            .get(&id)
            .filter(|values| values.len() == count + 1);
        for i in 1..count {
            let position = saved.map_or(i as f32 / count as f32, |values| values[i]);
            let lower = points[i - 1] + min;
            let upper = (1. - min * (count - i) as f32).max(lower);
            points.push(position.clamp(lower, upper));
        }
        points.push(1.);
        points
    }

    pub(super) fn resize_boundary(
        &mut self,
        id: u64,
        index: usize,
        x: f32,
        width: f32,
        count: usize,
    ) {
        if index == 0 || index >= count || width < 64. * count as f32 {
            return;
        }
        let mut points = self.boundaries(id, count, width);
        let lower = points[index - 1] + 64. / width;
        let upper = (points[index + 1] - 64. / width).max(lower);
        points[index] = (x / width).clamp(lower, upper);
        self.split_ratios.insert(id, points);
    }
}

impl VSCodeClone {
    pub(in crate::app) fn step_terminal(&mut self, ctx: &egui::Context, next: bool, pane: bool) {
        self.focus_panel(ctx, 3);
        self.terminals.remember(self.active_terminal);
        if let Some(target) = self
            .terminals
            .focus_target(self.active_terminal, next, pane)
        {
            self.switch_terminal(target);
        }
    }

    pub(in crate::app) fn arrange_terminal(&mut self, ctx: &egui::Context, action: &str) {
        let index = self.active_terminal;
        let Some(session) = self.terminals.sessions.get(index) else {
            return;
        };
        match action {
            "terminal-pane-next" | "terminal-pane-prev" => {
                self.step_terminal(ctx, action.ends_with("next"), true)
            }
            "terminal-resize-left" | "terminal-resize-right" => {
                let range = self.terminals.members(index);
                let n = range.len();
                if n < 2 {
                    return;
                }
                let at = (index - range.start + 1).min(n - 1);
                let id = session.group;
                let width = self.terminals.group_width;
                let x = self.terminals.boundaries(id, n, width)[at] * width;
                let delta =
                    f32::from(session.size.width) * if action.ends_with("left") { -4. } else { 4. };
                self.terminals.resize_boundary(id, at, x + delta, width, n);
            }
            "terminal-rename" => {
                self.terminals.rename = Some((session.id, session.label(), true));
                self.mark_popup_open(ctx);
            }
            "terminal-join" => {
                if self.terminals.members(index).len() == self.terminals.count() {
                    self.notify("Create a terminal in another group to join it here.");
                    return;
                }
                self.focus_panel(ctx, 3);
                self.terminals.menu = Some((self.terminals.anchor, view::Menu::Join));
                self.mark_popup_open(ctx);
            }
            "terminal-unsplit" => {
                if let Some(new_index) = self.terminals.separate(index) {
                    self.focus_panel(ctx, 3);
                    self.switch_terminal(new_index);
                }
            }
            "terminal-kill-all" => {
                for i in (0..self.terminals.count()).rev() {
                    self.kill_terminal_at(i);
                }
            }
            _ => {}
        }
    }

    pub(super) fn join_terminal(&mut self, id: u64) {
        if let Some(new_index) = self.terminals.join(self.active_terminal, id) {
            self.switch_terminal(new_index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn deck() -> Deck {
        let mut deck = Deck::default();
        for (id, group) in [(1, 1), (2, 1), (3, 3), (4, 3), (5, 5)] {
            let mut s = Session::fixture();
            s.id = id;
            s.group = group;
            deck.sessions.push(s);
            deck.next_id = id;
        }
        deck
    }
    #[test]
    fn switching_groups_remembers_independent_split_focus() {
        let mut d = deck();
        d.remember(1);
        d.remember(3);
        assert_eq!(d.focus_target(1, true, false), Some(3));
        assert_eq!(d.focus_target(3, false, false), Some(1));
        assert_eq!(d.focus_target(4, true, false), Some(1));
        assert_eq!(d.focus_target(0, false, false), Some(4));
        assert_eq!(d.focus_target(0, false, true), Some(1));
        assert_eq!(d.focus_target(3, true, true), Some(2));
    }
    #[test]
    fn changing_group_membership_keeps_session_ids_and_order() {
        let mut d = deck();
        assert_eq!(d.separate(0), Some(1));
        assert_eq!(d.members(0), 0..1);
        assert_eq!(d.sessions[1].id, 1);
        assert_eq!(d.join(3, 2), Some(3));
        assert_eq!(d.members(3), 1..4);
        assert_eq!(d.sessions[3].id, 2);
        assert_eq!(d.join(1, 2), None);
        assert_eq!(d.separate(4), None);
        assert_eq!(d.count(), 5);
    }
    #[test]
    fn resizing_only_moves_the_selected_divider() {
        let mut d = deck();
        d.resize_boundary(1, 2, 550., 900., 3);
        let p = d.boundaries(1, 3, 900.);
        assert_eq!(p, vec![0., 1. / 3., 550. / 900., 1.]);
        d.resize_boundary(1, 1, 600., 900., 3);
        let p = d.boundaries(1, 3, 900.);
        assert!(((p[2] - p[1]) * 900. - 64.).abs() < 0.01);
        let p = d.boundaries(1, 3, 192.);
        assert!((p[1] - 1. / 3.).abs() < 0.01);
        assert_eq!(d.boundaries(1, 2, 1000.), vec![0., 0.5, 1.]);
    }
}
