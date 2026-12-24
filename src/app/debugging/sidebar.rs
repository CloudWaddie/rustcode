//! Run and Debug view. Section sizing and scrolling are independent of the
//! editor so switching frames or revealing a file preserves the tree.
use super::*;
use controls::{label, tool_button};
use toolbar::{GREEN, Menu};
mod edit;
mod rows;
use rows::Row;

const SECTIONS: [&str; 5] = [
    "Variables",
    "Watch",
    "Call Stack",
    "Loaded Scripts",
    "Breakpoints",
];
const HEADER: f32 = 27.;
const ROW: f32 = 22.;
const WEIGHTS: [f32; 5] = [0.443, 0.273, 0.284, 0.2, 0.];

pub(super) struct View {
    pub has_run: bool,
    offsets: [f32; 5],
    weights: [f32; 5],
    break_height: Option<f32>,
    collapsed_threads: HashSet<u64>,
    native_collapsed: bool,
    watch_edit: Option<usize>,
    pub(super) variable_edit: Option<(u64, String, String)>,
    focus: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            has_run: false,
            offsets: [0.; 5],
            weights: WEIGHTS,
            break_height: None,
            collapsed_threads: HashSet::new(),
            native_collapsed: false,
            watch_edit: None,
            variable_edit: None,
            focus: false,
        }
    }
}

fn heights(
    space: f32,
    expanded: [bool; 5],
    scripts: bool,
    points: f32,
    weights: [f32; 5],
) -> [f32; 5] {
    let mut result = [HEADER; 5];
    if !scripts {
        result[3] = 0.;
    }
    let free = (space - result.iter().sum::<f32>()).max(0.);
    let total: f32 = (0..4).filter(|&i| expanded[i]).map(|i| weights[i]).sum();
    let used = if expanded[4] {
        if total == 0. {
            free
        } else {
            points.min(free * 0.64)
        }
    } else {
        0.
    };
    result[4] += used;
    if total > 0. {
        let mut rest = free - used;
        let mut remaining = total;
        for i in 0..4 {
            if expanded[i] && weights[i] > 0. {
                let h = if remaining - weights[i] < 0.0001 {
                    rest
                } else {
                    (rest * weights[i] / remaining).round().min(rest)
                };
                result[i] += h;
                remaining -= weights[i];
                rest -= h;
            }
        }
    }
    result
}

impl VSCodeClone {
    pub(in crate::app) fn draw_run_sidebar(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 40. || rect.height() < 30. {
            return;
        }
        let configs = self.launch_configurations();
        self.launch_configuration_selected = self
            .launch_configuration_selected
            .min(configs.len().saturating_sub(1));
        let configured = !configs.is_empty()
            || self.debugger.config.error.is_some()
            || self.debug_active
            || self.debugger.view.has_run
            || self.has_breakpoints()
            || !self.watch_expressions.is_empty()
            || self.watch_input_open
            || self.function_breakpoint_input_open;
        let p = ui.painter().clone();
        let mid = rect.top() + 16.5;
        let mut right = rect.right() - 16.;
        if tool_button(
            ui,
            Pos2::new(right, mid),
            icons::ELLIPSIS,
            "More Run and Debug Actions",
            false,
            true,
        ) {
            self.debug_popup(ui.ctx(), Pos2::new(right - 10., mid + 12.), Menu::More);
        }
        right -= 26.;
        if configured {
            if tool_button(
                ui,
                Pos2::new(right, mid),
                icons::SETTINGS_GEAR,
                "Open launch.json",
                false,
                true,
            ) {
                self.create_or_open_launch_json();
            }
            let width = 133_f32.min((rect.width() - 72.).max(22.));
            let selector = Rect::from_min_size(
                Pos2::new(right - 15. - width, mid - 11.),
                Vec2::new(width, 22.),
            );
            right = selector.left() + 7.;
            p.rect_stroke(
                selector,
                1,
                Stroke::new(1., mix(BG(), FG(), 0.18)),
                StrokeKind::Inside,
            );
            let play = Rect::from_min_size(selector.min, Vec2::splat(22.));
            let enabled = !self.debug_active;
            let start = ui
                .interact(play, ui.scope_id().with("debug-play"), Sense::click())
                .on_hover_text("Start Debugging (F5)");
            if start.hovered() && enabled {
                p.rect_filled(play.shrink(1.), 1, HOVER());
            }
            p.text(
                play.center(),
                Align2::CENTER_CENTER,
                "\u{ead3}",
                font(16.),
                GREEN,
            );
            if enabled && start.clicked() {
                self.start_debugging();
            }
            if width > 48. {
                vline(&p, play, play.right() + 0.5, mix(BG(), FG(), 0.18));
                let dropdown = Rect::from_min_max(play.right_top(), selector.max);
                let name = configs
                    .get(self.launch_configuration_selected)
                    .map(|c| c.name.as_str())
                    .or_else(|| self.debugger.session.as_ref().map(|s| s.name.as_str()))
                    .unwrap_or("Run and Debug");
                let resp = ui
                    .interact(
                        dropdown,
                        ui.scope_id().with("launch-config"),
                        Sense::click(),
                    )
                    .on_hover_text(format!("{name} · Select Configuration"));
                if resp.hovered() {
                    p.rect_filled(dropdown.shrink(1.), 1, HOVER());
                }
                label(
                    &p,
                    Rect::from_min_max(
                        dropdown.min + Vec2::new(6., 0.),
                        dropdown.max - Vec2::new(23., 0.),
                    ),
                    name,
                    font(12.),
                    FG(),
                );
                p.text(
                    dropdown.right_center() - Vec2::new(15., 0.),
                    Align2::CENTER_CENTER,
                    icons::CHEVRON_DOWN.to_string(),
                    font(10.),
                    FG_DIM(),
                );
                if resp.clicked() {
                    self.debug_popup(ui.ctx(), selector.left_bottom(), Menu::Configurations);
                }
            }
        }
        let header = Rect::from_min_max(
            rect.min + Vec2::new(13., 0.),
            Pos2::new(right - 11., rect.top() + 33.),
        );
        label(
            &p,
            header,
            if configured {
                "Run And Debug"
            } else {
                "Run And Debug: Run"
            },
            bold(12.),
            FG(),
        );
        let mut top = rect.top() + 33.;
        if !configured {
            let left = rect.left() + 21.;
            let width = (rect.width() - 42.).max(1.);
            top += 13.;
            if self.inferred_configuration().is_none() {
                let (bottom, clicked) = explorer::prompt(
                    ui,
                    left,
                    top,
                    width,
                    "",
                    "Open a file",
                    " which can be debugged or run.",
                );
                if clicked {
                    self.open_file_picker();
                }
                top = bottom + 13.;
            }
            let button = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, 26.));
            if Self::text_button(ui, button, "Run and Debug", "run-current", true) {
                self.start_debugging();
            }
            let (_, clicked) = explorer::prompt(
                ui,
                left,
                button.bottom() + 12.,
                width,
                "To customize Run and Debug",
                "create a launch.json file",
                ".",
            );
            if clicked {
                self.create_or_open_launch_json();
            }
            return;
        }
        if self.debug_active && self.str_setting("debug.toolBarLocation", "floating") == "docked" {
            self.debug_session_buttons(ui, Pos2::new(rect.center().x - 71., top + 15.), 25.);
            top += 30.;
        }
        let scripts = self.debugger.protocol.capabilities["supportsLoadedSourcesRequest"] == true;
        let expanded = std::array::from_fn(|i| {
            (i != 3 || scripts)
                && self
                    .run_section_expanded
                    .get(SECTIONS[i])
                    .copied()
                    .unwrap_or(i != 3)
        });
        let mut sections = self.debug_sections(expanded);
        let point_height = self
            .debugger
            .view
            .break_height
            .unwrap_or(sections[4].len() as f32 * ROW);
        let mut weights = self.debugger.view.weights;
        if self.simple_call_stack() && !scripts && weights == WEIGHTS {
            weights = [0.439, 0.243, 0.318, 0.2, 0.];
        }
        if scripts && weights == WEIGHTS {
            weights = [0.463, 0.271, 0.266, 0.2, 0.];
        }
        let sizes = heights(
            rect.bottom() - top - 1.,
            expanded,
            scripts,
            point_height,
            weights,
        );
        let mut previous = None;
        for i in 0..5 {
            if sizes[i] <= 0. || top >= rect.bottom() {
                continue;
            }
            let section = Rect::from_min_max(
                Pos2::new(rect.left() + 5., top),
                Pos2::new(rect.right() - 5., (top + sizes[i]).min(rect.bottom())),
            );
            let heading = Rect::from_min_max(
                section.min,
                Pos2::new(section.right(), (top + HEADER).min(section.bottom())),
            );
            if i != 0 {
                let edge = Rect::from_center_size(
                    heading.center_top(),
                    Vec2::new(section.width() - 8., 4.),
                );
                p.line_segment(
                    [edge.left_center(), edge.right_center()],
                    Stroke::new(1., HOVER()),
                );
                if let Some(before) = previous
                    && expanded[i]
                {
                    self.debug_sash(ui, edge, before, i, &sizes);
                }
            }
            self.debug_heading(ui, heading, i, expanded[i]);
            if expanded[i] {
                previous = Some(i);
                let port = Rect::from_min_max(heading.left_bottom(), section.max);
                if port.is_positive() {
                    self.debug_list(ui, port, i, std::mem::take(&mut sections[i]));
                }
            }
            top += sizes[i];
        }
    }

    fn debug_sash(
        &mut self,
        ui: &mut Ui,
        edge: Rect,
        before: usize,
        after: usize,
        sizes: &[f32; 5],
    ) {
        let drag = ui
            .interact(
                edge,
                ui.scope_id().with(("debug-sash", after)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        let state = &mut self.debugger.view;
        if drag.double_clicked() {
            state.weights = WEIGHTS;
            state.break_height = None;
        } else if drag.dragged() {
            ui.painter().rect_filled(edge, 1, ACCENT());
            let left = (sizes[before] - HEADER).max(0.);
            let right = (sizes[after] - HEADER).max(0.);
            let delta = drag.drag_delta().y.clamp(-left, right);
            if after == 4 {
                state.break_height = Some((right - delta).max(ROW));
            } else {
                let weight = state.weights[after] + state.weights[before];
                let fraction = ((left + delta) / (left + right).max(1.)).clamp(0.02, 0.98);
                state.weights[before] = weight * fraction;
                state.weights[after] = weight * (1. - fraction);
            }
        }
    }

    fn debug_heading(&mut self, ui: &mut Ui, row: Rect, index: usize, expanded: bool) {
        let title = SECTIONS[index];
        let p = ui.painter().clone();
        let hovered = ui.rect_contains_pointer(row);
        let mut right = row.right() - 11.;
        let mut tool = |icon: char, hint: &str| {
            let pos = Pos2::new(right, row.center().y);
            right -= 25.;
            hovered && tool_button(ui, pos, icon, hint, false, true)
        };
        match index {
            0 => {
                if tool(icons::COLLAPSE_ALL, "Collapse All Variables") {
                    self.debugger.protocol.expanded.clear();
                    self.debugger.view.native_collapsed = true;
                }
            }
            1 => {
                if tool(icons::CLEAR_ALL, "Remove All Expressions") {
                    self.watch_expressions.clear();
                    self.watch_values.clear();
                }
                if tool(icons::REFRESH, "Refresh Watch Expressions") {
                    self.refresh_watches();
                }
                if tool(icons::ADD, "Add Expression") {
                    self.edit_watch(None);
                }
            }
            2 => {
                if !hovered && self.simple_call_stack() && row.width() > 192. {
                    let reason = if self.debug_stopped {
                        self.debugger
                            .protocol
                            .paused
                            .replace(" On ", " on ")
                            .replace("Breakpoint", "breakpoint")
                            .replace("Step", "step")
                            .replace("Exception", "exception")
                            .replace("Entry", "entry")
                    } else {
                        "Running".into()
                    };
                    p.text(
                        row.right_center() - Vec2::X * 12.,
                        Align2::RIGHT_CENTER,
                        reason,
                        bold(9.),
                        FG_DIM(),
                    );
                }
                if !self.simple_call_stack()
                    && tool(icons::COLLAPSE_ALL, "Collapse All Call Stacks")
                {
                    self.debugger.view.collapsed_threads = self
                        .debugger
                        .protocol
                        .threads
                        .iter()
                        .map(|(id, _)| *id)
                        .chain([0])
                        .collect();
                }
            }
            3 => {
                if tool(icons::REFRESH, "Refresh Loaded Scripts") {
                    self.request_sources();
                }
            }
            4 => {
                if tool(icons::CLEAR_ALL, "Remove All Breakpoints") {
                    self.remove_all_breakpoints();
                }
                let muted = self.debugger.muted;
                if tool(
                    if muted {
                        icons::CHECK
                    } else {
                        icons::CIRCLE_SLASH
                    },
                    if muted {
                        "Activate Breakpoints"
                    } else {
                        "Deactivate Breakpoints"
                    },
                ) {
                    self.mute_breakpoints();
                }
                if tool(icons::ADD, "Add Function Breakpoint") {
                    self.begin_function_breakpoint();
                }
            }
            _ => {}
        }
        let hit = Rect::from_min_max(
            row.min + Vec2::new(0., 2.),
            Pos2::new(
                if hovered { right + 12. } else { row.right() },
                row.bottom() - 2.,
            ),
        );
        let response = ui.interact(
            hit,
            ui.scope_id().with(("run-heading", index)),
            Sense::click(),
        );
        p.text(
            row.left_center() + Vec2::new(14., 0.),
            Align2::CENTER_CENTER,
            if expanded {
                icons::CHEVRON_DOWN
            } else {
                icons::CHEVRON_RIGHT
            }
            .to_string(),
            font(14.),
            FG_DIM(),
        );
        label(
            &p,
            Rect::from_min_max(row.min + Vec2::new(24., 0.), hit.max),
            title,
            bold(12.5),
            FG(),
        );
        if response.clicked() {
            self.run_section_expanded
                .insert(title.to_owned(), !expanded);
            if index == 3 && !expanded {
                self.request_sources();
            }
            if expanded {
                self.cancel_debug_input();
            }
        }
    }

    fn debug_list(&mut self, ui: &mut Ui, port: Rect, index: usize, rows: Vec<Row>) {
        let height = ROW * rows.len() as f32;
        let mut offset = self.debugger.view.offsets[index];
        if ui.rect_contains_pointer(port) {
            offset -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        if self.debugger.view.focus
            && let Some(i) = rows.iter().position(|r| matches!(r, Row::Edit))
        {
            let top = i as f32 * ROW;
            offset = offset.min(top).max(top + ROW - port.height());
        }
        offset = offset.clamp(0., (height - port.height()).max(0.));
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(port));
        let first = (offset / ROW).floor() as usize;
        for (i, row) in rows.into_iter().enumerate().skip(first) {
            let top = port.top() + i as f32 * ROW - offset;
            if top > port.bottom() {
                break;
            }
            let hit =
                Rect::from_min_size(Pos2::new(port.left(), top), Vec2::new(port.width(), ROW));
            self.debug_row(ui, hit, index, i, row);
        }
        ui.set_clip_rect(clip);
        controls::scrollbar(
            ui,
            ui.scope_id().with(("debug-scroll", index)),
            port,
            height,
            &mut offset,
        );
        self.debugger.view.offsets[index] = offset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expanded_sections_fill_the_pane_and_collapsed_sections_keep_their_titles() {
        for mask in 1..32 {
            let open = std::array::from_fn(|i| mask & (1 << i) != 0);
            let sizes = heights(684., open, true, 198., WEIGHTS);
            assert!((sizes.iter().sum::<f32>() - 684.).abs() < 0.01);
            for i in 0..5 {
                assert!(sizes[i] >= HEADER);
                if !open[i] {
                    assert_eq!(sizes[i], HEADER);
                }
            }
        }
        let sizes = heights(550., [true, true, true, false, true], false, 44., WEIGHTS);
        assert_eq!(sizes[3], 0.);
        assert_eq!(sizes[4], HEADER + 44.);
        assert_eq!(sizes.iter().sum::<f32>(), 550.);
    }
}
