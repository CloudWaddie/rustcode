# rust-code

A work-in-progress Rust desktop clone of Visual Studio Code, built with `eframe`/`egui`. The implementation uses a real VS Code 2026 Dark workbench as the visual reference and compares 1440×900 screenshots pixel-by-pixel while iterating.

![Visual comparison](docs/comparisons/side-by-side.png)

[Full visual comparison gallery](GALLERY.md) with 75 synchronized UI-state comparisons.

## Current visual parity

Measured on the reference editor screenshot at 1440×900. `MAE` is mean absolute RGB-channel error; `exact` is pixels with zero channel difference; `<=8` is pixels whose every channel differs by no more than 8 levels.

| Region | MAE ↓ | Exact pixels | Within ±2 | Within ±8 |
|---|---:|---:|---:|---:|
| Titlebar | 3.38 | 92.2% | 93.2% | 93.9% |
| Restricted-mode infobar | 3.36 | 88.2% | 88.2% | 88.9% |
| Activity bar | 3.27 | 89.7% | 91.9% | 92.5% |
| Explorer sidebar | 1.62 | 97.3% | 97.4% | 97.5% |
| Editor chrome | 5.95 | 86.9% | 87.0% | 90.5% |
| Editor body | 0.37 | 96.3% | 96.3% | 98.0% |
| Chat panel | 3.96 | 90.8% | 90.9% | 91.5% |
| Statusbar | 4.23 | 92.6% | 92.7% | 93.1% |
| **Whole workbench** | **1.88** | **94.5%** | **94.6%** | **95.7%** |

Exact equality is limited by font rasterization: VS Code/Electron uses colored subpixel antialiasing, while the current `egui` renderer uses a different grayscale rasterization path. Layout, colors, spacing, and widget geometry are therefore compared in addition to exact pixels.

## Welcome-page comparison

Measured on the reference Welcome screenshot at 1440×900 after refining the Welcome typography and Copilot card layout.

![Welcome comparison](docs/comparisons/welcome-side-by-side.png)

| Region | MAE ↓ | Exact pixels | Within ±2 | Within ±8 |
|---|---:|---:|---:|---:|
| Titlebar | 3.89 | 89.3% | 90.3% | 91.0% |
| Restricted-mode infobar | 3.45 | 87.9% | 87.9% | 88.5% |
| Activity bar | 3.39 | 89.7% | 89.8% | 92.4% |
| Explorer sidebar | 2.66 | 92.1% | 92.1% | 92.2% |
| Editor chrome | 5.99 | 86.7% | 86.8% | 90.2% |
| Editor body | 0.54 | 96.2% | 96.2% | 97.7% |
| Chat panel | 3.96 | 90.8% | 90.9% | 91.5% |
| Statusbar | 3.39 | 92.4% | 92.5% | 92.7% |
| **Whole workbench** | **2.01** | **94.3%** | **94.4%** | **95.4%** |

## Performance comparison

Measurements from this development machine (Ubuntu Linux, no GPU attached) with the same sample workspace. VS Code memory is the sum of its resident Electron helper processes; rust-code is a single process. These are engineering measurements, not formal benchmarks.

| Metric | VS Code reference | rust-code | Difference |
|---|---:|---:|---:|
| Installed/application footprint | 1.1 GB | 30.0 MB release executable | about 36× smaller |
| Main executable size | 214 MB | 30.0 MB | about 7.1× smaller |
| Resident memory after opening workspace | 1.46–1.83 GB | 167 MB release build | about 8.7–10.9× lower |
| Process count | 9–11 | 1 | 8–10 fewer |
| Cold start until window appears | 5,335 ms | 35 ms | about 152× faster |

Startup measurements are single-sample informal measurements on this machine. The VS Code measurement used a fresh `--user-data-dir` and a small copied workspace; the rust-code measurement opened the full `rustcode` repository. rust-code implements the large majority of the visible workbench surface — editor with LSP IntelliSense (completions, hover, signature help, diagnostics, references/definition peek, rename, formatting, inlay hints, semantic tokens, ghost-text inline completions, Call/Type Hierarchy, TextMate snippets, linked HTML tags, Unicode highlighting), GitHub Copilot & BYOK Chat (OAuth Device Flow + OpenAI/Anthropic/Ollama) with `Ctrl+I` Inline Chat, GitHub Gist Settings Sync & Accounts menu, Remote SSH / Dev Containers / GitHub Codespaces / Remote Tunnels, Testing Explorer & `.vscode/tasks.json` runner, native Jupyter Notebooks (`.ipynb`), an OSC-633 shell-integrated terminal with command decorations, debugging over DAP with breakpoints/stepping/variables/watch/inline values and floating toolbar, Git source control with inline/side-by-side diff editor and merge conflict resolution, workspace search/replace, settings UI, extensions marketplace VSIX install + Node Extension Host, multi-cursor editing, split editor groups, and the command palette/quick open family — so these comparisons increasingly reflect equivalent-editor footprint rather than a thin shell.

## Releases and auto-update

Every push to `main` runs the GitHub Actions release workflow in `.github/workflows/release.yml`. The workflow derives a unique monotonic patch version from the newest public `vX.Y.Z` tag and the workflow run number, builds a release binary on both `ubuntu-latest` and `windows-latest`, publishes a GitHub Release, and attaches:

- `rust-code-linux-x86_64`
- `rust-code-windows-x86_64.exe`
- `SHA256SUMS.txt`

The release binaries embed the workflow-generated version in `RUST_CODE_VERSION`; the repository `Cargo.toml` intentionally remains at the base development version.

On startup, distributed binaries query `https://api.github.com/repos/CloudWaddie/rustcode/releases/latest` without authentication because the repository and releases are public. If the latest semantic version is newer, rust-code downloads the asset for the host operating system. Linux binaries are swapped into place after download and take effect on restart. On Windows the replacement is staged beside the executable and a small update helper applies it after the app exits, then relaunches rust-code. Update failures are deliberately non-blocking and never interrupt editing.

Development executables under Cargo's `target/` directory are not overwritten. Set `RUST_CODE_DISABLE_UPDATE=1` to disable checks or `RUST_CODE_UPDATE_LOG=1` to surface update errors in the status area.

## Implemented workbench features

- Undecorated 1440×900 desktop workbench with persistent Workspace Trust state with Zen Mode and centered-layout toggles, VS Code-style titlebar, menu bar, command center, infobar, activity bar, primary sidebar, editor area, chat panel, bottom panel, window controls/fullscreen/new windows, and statusbar. Breadcrumb file/symbol pickers mirror VS Code navigation. Per-workspace sessions restore open file tabs, the Welcome tab, layout visibility/dimensions, activity selection, cursor positions, and breakpoints.
- Animated sidebar, chat, panel, activity-state, and hover transitions.
- Explorer tree with expansion, file-type icons, selection, new file/folder creation, rename, delete, cut/copy/paste, context menu, drag-and-drop file opening, filesystem-watch refresh, refresh, collapse-all, and native workspace folder switching, native file opening, and native Save As dialogs through the cross-platform native dialog layer.
- Multi-tab editor with tab context menu, close/reorder, numbered tab shortcuts, dirty-state confirmation, save/save-all/save-as, close-all/other/right editor commands, untitled-file save behavior, cursor-line and symbol-occurrence highlights, automatic bracket/comment closing and overtyping, smart Home indentation, indentation-preserving Enter, Ctrl+Enter line insertion, line copy/cut/paste behavior, next-occurrence selection, additive Alt-click, keyboard, and Shift+Alt-drag box multi-cursor selections with replicated editing, snippet tab stops, rust-analyzer sticky scroll, line-ending and text-encoding preservation/conversion (UTF-8, UTF-8 BOM, UTF-16 LE/BE), binary-file read-only handling, configurable editor font family, font size, font weight, line height, indentation, whitespace rendering, word wrap, line numbers, indentation and bracket guides, persistent language-server and indentation-based code folding with gutter, chord, fold-all, and keyboard controls, smooth scrolling, minimap, viewport scrollbar, and editor scrolling.
- Text editing with external-file-change detection/reload, persistent language-mode selection, and syntax highlighting for Markdown, Rust, JSON/TOML, Python, JavaScript, and TypeScript; language-server-backed semantic syntax highlighting, bracket-pair colorization, inline hex-color swatches, completions, hover documentation, diagnostics, editor squiggles, interactive workspace-wide Problems-panel entries, and statusbar error/warning counts; an IntelliSense-style completion popup with keyboard acceptance/mouse selection, fuzzy ranking, typed completion-kind icons, LSP snippet expansion/cursor placement, completion documentation, call signature help, F12/Ctrl+Click go-to-definition with workspace-symbol fallback, document formatting, F2 workspace rename, Ctrl+. code actions, Shift+F12 semantic references with workspace-text fallback, Ctrl+T workspace-symbol and Ctrl+Shift+O document-symbol search/navigation, Ctrl+F12 implementation lookup, type-definition lookup, Alt+F12 peek-definition overlay, semantic document highlights, language-server folding, plus an interactive document-symbol Outline and expandable Explorer Timeline history. rust-code starts `rust-analyzer` automatically for Rust and locally installs/starts `typescript-language-server`, Pyright, and VS Code's extracted HTML/CSS/JSON/Markdown language servers for those file types; servers for different languages stay alive concurrently, receive live document synchronization, and continue publishing diagnostics while another language is active.
- Editor context menu and line operations: go-to-definition, implementation/type-definition navigation, peek definition, references, rename, code actions, formatting, toggle line/block comments, delete line, copy line up/down, move line up/down, expand/shrink selection, word/line selection, clickable editor links, inline color decorators with an interactive color picker, copy-path/copy-relative-path actions, recent-file reopening, and trailing-whitespace trimming.
- Find and replace inside the active editor, including match highlighting, navigation, scrolling, regex capture expansion, and case-preserving replacement.
- Workspace search with case-sensitive, whole-word, and regular-expression modes plus mode-aware replace-all.
- Command palette/quick open with pre-consumption keyboard navigation/acceptance and recent-file-prioritized file open, go-to-line, workbench layout commands, editor commands, settings, terminal, Markdown preview, and Welcome commands.
- Image preview for PNG/JPEG/GIF/BMP/ICO files plus Markdown preview with headings, wrapping, bullets, numbered lists, blockquotes, code blocks, horizontal rules, clickable links, inline bold/italic/code rendering, and inline formatting cleanup.
- Persistent workbench zoom controls plus a searchable Keyboard Shortcuts editor and interactive Settings editor with persistent minimap, inlay-hint, line-number, auto-save, and format-on-save settings, plus an editable user `settings.json`; user `keybindings.json` rules with common `when` clauses are dynamically interpreted and can be edited through an animated shortcuts editor that captures physical key presses including Ctrl+K chords.
- Source-control sidebar with repository status, staged/unstaged grouping, current-branch display/switching/creation, upstream publishing, stage/unstage/stash commands, confirmed discard, commit/pull/push/fetch actions, Ctrl+Enter commit acceptance, upstream ahead/behind synchronization status and one-click sync, side-by-side working-tree diffs, and editor gutter indicators for added/modified/deleted lines.
- Bottom panel tabs and a PTY-backed terminal with ANSI/true-color rendering, shell interaction, control keys, cursor display, working-directory continuity, mouse-wheel scrollback, terminal text selection/copying with drag, word, and line selection, a terminal context menu, clickable terminal URL/file links, shell profile selection, xterm mouse-event forwarding, application-cursor mode, bracketed paste, clipboard paste, VS Code-style shell integration with injected bash init script emitting OSC 633 sequences (command decorations in the gutter, hollow circle for success and red for failure, live working-directory tracking, OSC window-title tab labels), Run Recent Command picker (Ctrl+Alt+R), bold-renders-bright ANSI colors, multiple concurrent terminal sessions with switching/kill controls, resizable terminal geometry, restored unsaved editor contents, and persistent split editor layouts. `.vscode/tasks.json` task picker, automatically detected Cargo/npm tasks, build tasks, and test tasks run in the terminal with Ctrl+Shift+B or the Command Palette; compiler-style and Rust task output is scanned into Problems diagnostics.
- Run/debug support with gutter/F9 breakpoints, F5/Command Palette start actions, breakpoint list navigation, Cargo binary discovery, selectable `.vscode/launch.json` configurations with program/args support, and a real GDB/MI debug client with build-before-debug, asynchronous program output, breakpoint-hit tracking, editor execution-line highlights, continue/pause/step-over/step-into/step-out/restart/stop controls, call-stack navigation, local variables, watch expressions, persistent conditional breakpoints, inline variable values, dynamic breakpoint insertion/clearing, and Debug Console expression evaluation, plus validated Python debugging through a real Debug Adapter Protocol `debugpy` session with stop-on-entry, execution-line highlighting, stepping controls, live DAP breakpoint replacement, and console evaluation; workbench output-event log, expanded multi-language syntax highlighting, upstream Seti file-icon coverage, corrected codicon glyphs, animated modal dialogs, live Marketplace search and VSIX download/extraction with stateful extensions-browser actions plus a Node-based extension host that activates extensions, registers contributed commands in the Command Palette, executes command extensions (including contributed keybindings), exposes workspace/editor state and settings, supports extension completion/hover/formatting/document-symbol/definition/reference/rename/code-action providers, extension tree views with commands/expansion, extension status-bar items, notification actions, progress reporting, file-system watchers/operations, document save/selection synchronization, and extension-driven text/workspace edits, clipboard/terminal requests, and surfaces extension messages/output, animated notification toasts/center, an animated About dialog, and menu-driven zoom/fullscreen controls, chat composer, Copilot enrollment card, independent split editor groups, and Markdown preview side-by-side layout.

## Running

```sh
cargo run --release -- /path/to/workspace
```

Without a workspace argument the app uses the current directory. The window is intentionally sized at 1440×900 for direct comparison with the captured reference.

## Comparison workflow

```sh
python3 compare.py docs/comparisons/vscode-reference.png docs/comparisons/rust-code.png
```

The script prints per-region MAE and exact/near-exact pixel percentages and writes an amplified difference image. The individual captures are in `docs/comparisons/`:

- `vscode-reference.png` — real VS Code reference capture
- `rust-code.png` — rust-code capture in the same state
- `pixel-diff.png` — amplified pixel difference
- `side-by-side.png` — editor documentation composite
- `welcome-reference.png`, `welcome-rust-code.png`, `welcome-pixel-diff.png`, and `welcome-side-by-side.png` — Welcome-page comparison assets

## Remaining parity gaps

rust-code is not yet a complete VS Code implementation. Major gaps include full extension-host API fidelity, fully concurrent cross-language request routing, spatial split-terminal focus semantics, occasional remaining control-sequence incompatibilities, complete language-server resource-operation coverage, broader Debug Adapter Protocol coverage and non-Python/non-GDB debuggers, remaining native dialog edge cases, full keybinding coverage, remote development, accounts/Copilot integration, and complete TextMate grammar fidelity. Multi-cursor editing is implemented for additive cursors and replicated typing/deletion, but all nested multi-cursor editing and undo semantics remain incomplete.

This project is an independent interface clone for engineering experimentation and is not affiliated with or endorsed by Microsoft.
