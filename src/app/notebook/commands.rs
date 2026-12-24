use super::*;

#[rustfmt::skip]
pub(in crate::app) const COMMANDS:&[(&str,&str,&str,&str)]=&[
    ("ipynb.newUntitledIpynb","Create: New Jupyter Notebook","nb-new",""),
    ("notebook.execute","Notebook: Run All","nb-run-all",""),
    ("notebook.selectKernel","Notebook: Select Notebook Kernel","nb-kernel",""),
    ("notebook.interruptExecution","Notebook: Interrupt Kernel","nb-stop",""),
    ("notebook.restartKernel","Notebook: Restart Kernel","nb-restart",""),
    ("notebook.cancelExecution","Notebook: Stop Cell Execution","nb-stop",""),
    ("notebook.cell.execute","Notebook: Execute Cell","nb-run","ctrl+enter"),
    ("notebook.cell.executeAndSelectBelow","Notebook: Execute Cell and Select Below","nb-run-next","shift+enter"),
    ("notebook.cell.executeAndInsertBelow","Notebook: Execute Cell and Insert Below","nb-run-insert","alt+enter"),
    ("notebook.cell.executeCellAndBelow","Notebook: Execute Cell and Below","nb-run-below",""),
    ("notebook.cell.executeCellsAbove","Notebook: Execute Above Cells","nb-run-above",""),
    ("notebook.cell.insertCodeCellAbove","Notebook: Insert Code Cell Above","nb-code-above","ctrl+shift+enter"),
    ("notebook.cell.insertCodeCellBelow","Notebook: Insert Code Cell Below","nb-code",""),
    ("notebook.cell.insertMarkdownCellAbove","Notebook: Insert Markdown Cell Above","nb-markdown-above",""),
    ("notebook.cell.insertMarkdownCellBelow","Notebook: Insert Markdown Cell Below","nb-markdown",""),
    ("notebook.cell.changeToMarkdown","Notebook: Change Cell to Markdown","nb-as-markdown","m"),
    ("notebook.cell.changeToCode","Notebook: Change Cell to Code","nb-as-code","y"),
    ("notebook.cell.changeLanguage","Notebook: Change Cell Language","nb-language","ctrl+k m"),
    ("notebook.cell.edit","Notebook: Edit Cell","nb-edit","enter"),
    ("notebook.cell.quitEdit","Notebook: Stop Editing Cell","nb-leave","escape"),
    ("notebook.cell.delete","Notebook: Delete Cell","nb-delete","delete"),
    ("notebook.cell.moveUp","Notebook: Move Cell Up","nb-up","alt+up"),
    ("notebook.cell.moveDown","Notebook: Move Cell Down","nb-down","alt+down"),
    ("notebook.cell.copyUp","Notebook: Copy Cell Up","nb-duplicate-up","shift+alt+up"),
    ("notebook.cell.copyDown","Notebook: Copy Cell Down","nb-duplicate-down","shift+alt+down"),
    ("notebook.cell.split","Notebook: Split Cell","nb-split","ctrl+shift+-"),
    ("notebook.cell.joinBelow","Notebook: Join with Next Cell","nb-join-below",""),
    ("notebook.cell.joinAbove","Notebook: Join with Previous Cell","nb-join-above",""),
    ("notebook.cell.copy","Notebook: Copy Cell","nb-copy","ctrl+c"),
    ("notebook.cell.cut","Notebook: Cut Cell","nb-cut","ctrl+x"),
    ("notebook.cell.paste","Notebook: Paste Cell","nb-paste","ctrl+v"),
    ("notebook.cell.pasteAbove","Notebook: Paste Cell Above","nb-paste-above",""),
    ("notebook.cell.clearOutputs","Notebook: Clear Cell Outputs","nb-clear","alt+delete"),
    ("notebook.clearAllCellsOutputs","Notebook: Clear All Outputs","nb-clear-all",""),
    ("notebook.cellOutput.copy","Notebook: Copy Cell Output","nb-copy-output",""),
    ("notebook.cellOutput.openInTextEditor","Notebook: Open Cell Output in Text Editor","nb-open-output",""),
    ("notebook.cell.collapseCellInput","Notebook: Collapse Cell Input","nb-hide-input",""),
    ("notebook.cell.expandCellInput","Notebook: Expand Cell Input","nb-show-input",""),
    ("notebook.cell.collapseCellOutput","Notebook: Collapse Cell Output","nb-hide-output",""),
    ("notebook.cell.expandCellOutput","Notebook: Expand Cell Output","nb-show-output",""),
    ("notebook.cell.collapseAllCellInputs","Notebook: Collapse All Cell Inputs","nb-hide-input-all",""),
    ("notebook.cell.expandAllCellInputs","Notebook: Expand All Cell Inputs","nb-show-input-all",""),
    ("notebook.cell.collapseAllCellOutputs","Notebook: Collapse All Cell Outputs","nb-hide-output-all",""),
    ("notebook.cell.expandAllCellOutputs","Notebook: Expand All Cell Outputs","nb-show-output-all",""),
    ("notebook.renderAllMarkdownCells","Notebook: Render All Markdown Cells","nb-render",""),
    ("notebook.toggleLineNumbers","Notebook: Toggle Line Numbers","nb-numbers",""),
    ("notebook.gotoCell","Notebook: Go to Cell","nb-goto",""),
    ("notebook.revealRunningCell","Notebook: Reveal Running Cell","nb-running",""),
    ("notebook.revealLastFailedCell","Notebook: Reveal Last Failed Cell","nb-failed",""),
    ("notebook.openAsText","Notebook: Open as Text","nb-source",""),
    ("notebook.layout.configure","Notebook: Customize Notebook Layout","nb-customize",""),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Pick {
    Kernel,
    Language,
    Cell,
}
#[derive(Debug, Clone)]
pub(in crate::app) enum Choice {
    Python(Python),
    Language(String),
    Cell(usize),
    Extensions,
    Disconnect,
    Trust,
}
impl Pick {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Language => "Select Language Mode for Cell",
            Self::Kernel => "Type to choose a kernel source",
            Self::Cell => "Type a cell number or search by contents",
        }
    }
}
impl VSCodeClone {
    pub(in crate::app) fn notebook_choices(&self, mode: Pick) -> Vec<(String, String, Choice)> {
        let mut out = vec![];
        let Some(tab) = self
            .tabs
            .get(self.active_tab)
            .filter(|t| t.notebook_editor())
        else {
            return out;
        };
        match mode {
            Pick::Kernel => {
                let owner = Owner::of(tab);
                if !self.workspace_trusted {
                    out.push((
                        "Manage Workspace Trust".into(),
                        "Running cells requires trust".into(),
                        Choice::Trust,
                    ));
                } else if let Some((root, _)) = owner.folder(&self.scope) {
                    let configured = self
                        .inspect_setting(false, None, "python.defaultInterpreterPath")
                        .0
                        .and_then(Value::as_str);
                    for python in kernel::interpreters(&root, configured) {
                        out.push((
                            python.label.clone(),
                            python.path.display().to_string(),
                            Choice::Python(python),
                        ))
                    }
                }
                if self.notebooks.sessions.contains_key(&owner) {
                    out.push((
                        "Disconnect Kernel".into(),
                        String::new(),
                        Choice::Disconnect,
                    ));
                }
                out.push((
                    "Browse extensions for Jupyter".into(),
                    String::new(),
                    Choice::Extensions,
                ));
            }
            Pick::Language => {
                for id in [
                    "markdown",
                    "python",
                    "raw",
                    "c",
                    "cpp",
                    "csharp",
                    "css",
                    "go",
                    "html",
                    "java",
                    "javascript",
                    "json",
                    "julia",
                    "lua",
                    "php",
                    "powershell",
                    "r",
                    "ruby",
                    "rust",
                    "shellscript",
                    "sql",
                    "typescript",
                    "xml",
                    "yaml",
                ] {
                    let label = picker::language_label(id).unwrap_or_else(|| {
                        match id {
                            "raw" => "Raw",
                            "r" => "R",
                            "julia" => "Julia",
                            _ => id,
                        }
                        .into()
                    });
                    out.push((label, id.into(), Choice::Language(id.into())));
                }
            }
            Pick::Cell => {
                if let Some(book) = &tab.notebook {
                    for (idx, cell) in book.doc.cells.iter().enumerate() {
                        out.push((
                            format!("Cell {}", idx + 1),
                            cell.title().chars().take(140).collect(),
                            Choice::Cell(idx),
                        ))
                    }
                }
            }
        }
        out
    }
    pub(in crate::app) fn choose_notebook(&mut self, ctx: &egui::Context, choice: Choice) {
        let Some(tab) = self
            .tabs
            .get_mut(self.active_tab)
            .filter(|t| t.notebook_editor())
        else {
            return;
        };
        let owner = Owner::of(tab);
        match choice {
            Choice::Cell(index) => {
                let mut view = tab.take_book();
                for key in view
                    .doc
                    .breadcrumbs(index)
                    .into_iter()
                    .filter_map(|i| view.doc.cells.get(i).map(|c| &c.key))
                {
                    view.folded.remove(key);
                }
                view.select(index, false);
                tab.store_book(view);
            }
            Choice::Language(lang) => {
                let mut view = tab.take_book();
                let kind = match lang.as_str() {
                    "raw" => Kind::Raw,
                    "markdown" => Kind::Markdown,
                    _ => Kind::Code,
                };
                let range = view.range();
                for cell in &mut view.doc.cells[range] {
                    cell.set_kind(kind);
                    cell.set_language(
                        (kind == Kind::Code && lang != view.doc.language).then_some(lang.as_str()),
                    );
                }
                view.change();
                if tab.store_book(view) {
                    self.last_edit_at = Some(Instant::now())
                }
            }
            Choice::Extensions => self.extension_action(ctx, "@category:Notebooks jupyter"),
            Choice::Trust => self.open_trust_editor(),
            Choice::Disconnect => {
                self.notebooks.sessions.remove(&owner);
            }
            Choice::Python(python) => {
                let jobs = self
                    .notebooks
                    .pending
                    .take()
                    .filter(|(key, _)| *key == owner)
                    .map(|p| p.1)
                    .unwrap_or_default();
                self.start_kernel(ctx, owner, python, jobs);
            }
        }
        ctx.request_repaint();
    }
    pub(super) fn start_kernel(
        &mut self,
        ctx: &egui::Context,
        owner: Owner,
        python: Python,
        jobs: Vec<Job>,
    ) {
        if !self.workspace_trusted {
            self.trust_dialog_open = true;
            return;
        }
        let Some((_, folder)) = owner.folder(&self.scope) else {
            self.notify("Open and trust the folder that contains this notebook to start a kernel.");
            return;
        };
        match Session::start(ctx, python, folder) {
            Ok(mut session) => {
                if let Err(error) = session.enqueue(jobs) {
                    self.notify(error);
                }
                self.notebooks.sessions.insert(owner, session);
                ctx.request_repaint();
            }
            Err(error) => self.notify(error),
        }
    }
}
