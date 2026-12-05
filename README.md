# rust-code

A work-in-progress Rust desktop clone of Visual Studio Code, built with `eframe`/`egui`. The implementation uses a real VS Code 2026 Dark workbench as the visual reference and compares 1440×900 screenshots pixel-by-pixel while iterating.

![Visual comparison](docs/comparisons/side-by-side.png)

## Current visual parity

Measured on the reference editor screenshot at 1440×900. `MAE` is mean absolute RGB-channel error; `exact` is pixels with zero channel difference; `<=8` is pixels whose every channel differs by no more than 8 levels.

| Region | MAE ↓ | Exact pixels | Within ±2 | Within ±8 |
|---|---:|---:|---:|---:|
| Titlebar | 3.87 | 89.3% | 90.3% | 91.0% |
| Restricted-mode infobar | 3.45 | 87.9% | 87.9% | 88.5% |
| Activity bar | 3.39 | 89.7% | 89.8% | 92.4% |
| Explorer sidebar | 1.91 | 96.7% | 96.7% | 96.8% |
| Editor chrome | 5.88 | 89.4% | 89.5% | 90.2% |
| Editor body | 0.51 | 97.2% | 97.2% | 97.6% |
| Chat panel | 4.03 | 90.2% | 90.3% | 91.5% |
| Statusbar | 4.76 | 89.4% | 89.6% | 90.0% |
| **Whole workbench** | **2.05** | **94.5%** | **94.6%** | **95.1%** |

Exact equality is limited by font rasterization: VS Code/Electron uses colored subpixel antialiasing, while the current `egui` renderer uses a different grayscale rasterization path. Layout, colors, spacing, and widget geometry are therefore compared in addition to exact pixels.

## Performance comparison

Measurements from this development machine (Ubuntu Linux, no GPU attached) with the same sample workspace. VS Code memory is the sum of its resident Electron helper processes; rust-code is a single process. These are engineering measurements, not formal benchmarks.

| Metric | VS Code reference | rust-code | Difference |
|---|---:|---:|---:|
| Installed/application size | 1.1 GB | 3.3 MB source tree; 24 MB release executable | about 33× smaller source tree / 8.9× smaller executable |
| Main executable size | 214 MB | 24 MB | about 8.9× smaller |
| Resident memory after opening workspace | 1.46–1.83 GB | 125 MB release build | about 11.7–14.7× lower |
| Process count | 9–11 | 1 | 8–10 fewer |
| Cold start until window title appears | 5,335 ms | 184 ms | about 29× faster |

Startup measurements are single-sample informal measurements on this machine. The VS Code measurement used a fresh `--user-data-dir` and a small copied workspace; rust-code implements far less functionality, so these comparisons demonstrate implementation footprint rather than equivalent-editor performance.

## Implemented workbench features

- Undecorated 1440×900 desktop workbench with VS Code-style titlebar, menu bar, command center, infobar, activity bar, primary sidebar, editor area, chat panel, bottom panel, and statusbar.
- Animated sidebar, chat, panel, activity-state, and hover transitions.
- Explorer tree with expansion, file-type icons, selection, new file/folder creation, rename, delete, cut/copy/paste, context menu, drag-and-drop file opening, refresh, and collapse-all.
- Multi-tab editor with tab close/reorder, numbered tab shortcuts, dirty-state confirmation, save/save-all, untitled-file save behavior, cursor-line highlight, line numbers, indentation guides, minimap, viewport scrollbar, and editor scrolling.
- Text editing with syntax highlighting for Markdown, Rust, JSON/TOML, Python, JavaScript, and TypeScript.
- Editor line operations: toggle comment, delete line, copy line up/down, and move line up/down.
- Find and replace inside the active editor, including match highlighting, navigation, and scrolling.
- Workspace search with case-sensitive, whole-word, and regular-expression modes plus mode-aware replace-all.
- Command palette with quick file open, go-to-line, workbench layout commands, editor commands, settings, terminal, Markdown preview, and Welcome commands.
- Markdown preview with headings, wrapping, bullets, numbered lists, blockquotes, code blocks, horizontal rules, links, and inline formatting cleanup.
- Interactive Settings editor with working minimap, line-number, and auto-save toggles.
- Source-control sidebar with repository status and commit action.
- Bottom panel tabs and a command-running terminal surface with persistent working-directory behavior.
- Run/debug facade, extensions browser facade, chat composer, Copilot enrollment card, split-editor presentation, and Markdown preview side-by-side layout.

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
- `side-by-side.png` — documentation composite

## Remaining parity gaps

rust-code is not yet a complete VS Code implementation. Major gaps include a real extension host, language servers, true terminal emulation, debugging, native dialogs, independent split editor groups, full keybinding coverage, remote development, accounts/Copilot integration, and complete TextMate grammar fidelity.

This project is an independent interface clone for engineering experimentation and is not affiliated with or endorsed by Microsoft.
