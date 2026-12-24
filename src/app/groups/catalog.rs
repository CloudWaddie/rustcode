//! One source for the command picker, public command ids, and keybindings.
#[rustfmt::skip]
pub(in crate::app) const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("workbench.action.toggleSplitEditorInGroup", "View: Toggle Split Editor in Group", "pair-toggle", "Ctrl+K Ctrl+Shift+\\"),
    ("workbench.action.splitEditorInGroup", "View: Split Editor in Group", "pair-split", ""),
    ("workbench.action.joinEditorInGroup", "View: Join Editor in Group", "pair-join", ""),
    ("workbench.action.focusFirstSideEditor", "View: Focus First Side in Active Editor", "pair-first", ""),
    ("workbench.action.focusSecondSideEditor", "View: Focus Second Side in Active Editor", "pair-second", ""),
    ("workbench.action.focusOtherSideEditor", "View: Focus Other Side in Active Editor", "pair-other", ""),
    ("workbench.action.editorLayoutSingle", "View: Single Column Editor Layout", "single", ""),
    ("workbench.action.editorLayoutTwoColumns", "View: Two Columns Editor Layout", "columns", ""),
    ("workbench.action.editorLayoutThreeColumns", "View: Three Columns Editor Layout", "three-columns", ""),
    ("workbench.action.editorLayoutTwoRows", "View: Two Rows Editor Layout", "rows", ""),
    ("workbench.action.editorLayoutThreeRows", "View: Three Rows Editor Layout", "three-rows", ""),
    ("workbench.action.editorLayoutTwoByTwoGrid", "View: Grid Editor Layout (2x2)", "grid", ""),
    ("workbench.action.editorLayoutTwoRowsRight", "View: Two Rows Right Editor Layout", "rows-right", ""),
    ("workbench.action.editorLayoutTwoColumnsBottom", "View: Two Columns Bottom Editor Layout", "columns-bottom", ""),
    ("workbench.action.toggleEditorGroupLayout", "Toggle Vertical/Horizontal Editor Layout", "toggle-editor-layout", "Shift+Alt+0"),
    ("workbench.action.joinAllGroups", "View: Join All Editor Groups", "join-groups", ""),
    ("workbench.action.evenEditorWidths", "View: Reset Editor Group Sizes", "even-groups", ""),
    ("workbench.action.toggleMaximizeEditorGroup", "View: Toggle Maximize Editor Group", "maximize-group", ""),
    ("workbench.action.toggleEditorGroupLock", "View: Toggle Editor Group Lock", "lock-group", ""),
    ("workbench.action.focusNextGroup", "View: Focus Next Editor Group", "next-group", ""),
    ("workbench.action.focusPreviousGroup", "View: Focus Previous Editor Group", "previous-group", ""),
    ("workbench.action.splitEditorOrthogonal", "View: Split Editor Orthogonal", "split-orthogonal", ""),
    ("workbench.action.closeGroup", "View: Close Editor Group", "close-group", ""),
    ("workbench.action.closeEditorsInGroup", "View: Close All Editors in Group", "close-in-group", "Ctrl+K W"),
    ("workbench.action.closeAllGroups", "View: Close All Editor Groups", "close-all-groups", "Ctrl+K Ctrl+Shift+W"),
    ("workbench.action.closeEditorsInOtherGroups", "View: Close Editors in Other Groups", "close-in-others", ""),
    ("workbench.action.closeEditorInAllGroups", "View: Close Editor in All Groups", "close-across", ""),
    ("workbench.action.nextEditorInGroup", "View: Open Next Editor in Group", "next-in-group", "Ctrl+K Ctrl+PageDown"),
    ("workbench.action.previousEditorInGroup", "View: Open Previous Editor in Group", "previous-in-group", "Ctrl+K Ctrl+PageUp"),
    ("workbench.action.focusFirstEditorGroup", "View: Focus First Editor Group", "group-one", "Ctrl+1"),
    ("workbench.action.focusSecondEditorGroup", "View: Focus Second Editor Group", "group-two", "Ctrl+2"),
    ("workbench.action.focusThirdEditorGroup", "View: Focus Third Editor Group", "group-three", "Ctrl+3"),
    ("workbench.action.focusFourthEditorGroup", "View: Focus Fourth Editor Group", "group-four", "Ctrl+4"),
    ("workbench.action.focusFifthEditorGroup", "View: Focus Fifth Editor Group", "group-five", "Ctrl+5"),
    ("workbench.action.focusSixthEditorGroup", "View: Focus Sixth Editor Group", "group-six", "Ctrl+6"),
    ("workbench.action.focusSeventhEditorGroup", "View: Focus Seventh Editor Group", "group-seven", "Ctrl+7"),
    ("workbench.action.focusEighthEditorGroup", "View: Focus Eighth Editor Group", "group-eight", "Ctrl+8"),
    ("workbench.action.focusLastEditorGroup", "View: Focus Last Editor Group", "group-last", "Ctrl+9"),
    ("workbench.action.focusRightGroup", "View: Focus Right Group", "focus-group-right", "Ctrl+K Ctrl+Right"),
    ("workbench.action.splitEditorRight", "View: Split Editor Right", "split-editor-right", ""),
    ("workbench.action.newGroupRight", "View: New Editor Group Right", "new-group-right", ""),
    ("workbench.action.moveEditorToRightGroup", "View: Move Editor into Right Group", "move-editor-right", ""),
    ("workbench.action.copyEditorToRightGroup", "View: Split Editor into Right Group", "copy-editor-right", ""),
    ("workbench.action.focusLeftGroup", "View: Focus Left Group", "focus-group-left", "Ctrl+K Ctrl+Left"),
    ("workbench.action.splitEditorLeft", "View: Split Editor Left", "split-editor-left", ""),
    ("workbench.action.newGroupLeft", "View: New Editor Group Left", "new-group-left", ""),
    ("workbench.action.moveEditorToLeftGroup", "View: Move Editor into Left Group", "move-editor-left", ""),
    ("workbench.action.copyEditorToLeftGroup", "View: Split Editor into Left Group", "copy-editor-left", ""),
    ("workbench.action.focusAboveGroup", "View: Focus Above Group", "focus-group-up", "Ctrl+K Ctrl+Up"),
    ("workbench.action.splitEditorUp", "View: Split Editor Up", "split-editor-up", "Ctrl+K Ctrl+\\"),
    ("workbench.action.newGroupUp", "View: New Editor Group Up", "new-group-up", ""),
    ("workbench.action.moveEditorToAboveGroup", "View: Move Editor into Group Above", "move-editor-up", ""),
    ("workbench.action.copyEditorToAboveGroup", "View: Split Editor into Group Above", "copy-editor-up", ""),
    ("workbench.action.focusBelowGroup", "View: Focus Below Group", "focus-group-down", "Ctrl+K Ctrl+Down"),
    ("workbench.action.splitEditorDown", "View: Split Editor Down", "split-editor-down", ""),
    ("workbench.action.newGroupDown", "View: New Editor Group Down", "new-group-down", ""),
    ("workbench.action.moveEditorToBelowGroup", "View: Move Editor into Group Below", "move-editor-down", ""),
    ("workbench.action.copyEditorToBelowGroup", "View: Split Editor into Group Below", "copy-editor-down", ""),
    ("workbench.action.copyEditorToFirstGroup", "View: Split Editor into First Group", "copy-editor-first", ""),
    ("workbench.action.moveEditorToFirstGroup", "View: Move Editor into First Group", "move-editor-first", "Shift+Alt+1"),
    ("workbench.action.copyEditorToLastGroup", "View: Split Editor into Last Group", "copy-editor-last", ""),
    ("workbench.action.moveEditorToLastGroup", "View: Move Editor into Last Group", "move-editor-last", ""),
    ("workbench.action.copyEditorToNextGroup", "View: Split Editor into Next Group", "copy-editor-next", ""),
    ("workbench.action.moveEditorToNextGroup", "View: Move Editor into Next Group", "move-editor-next", ""),
    ("workbench.action.copyEditorToPreviousGroup", "View: Split Editor into Previous Group", "copy-editor-previous", ""),
    ("workbench.action.moveEditorToPreviousGroup", "View: Move Editor into Previous Group", "move-editor-previous", ""),
    ("workbench.action.files.saveAllInGroup", "File: Save All in Group", "save-group", ""),
    ("workbench.action.joinTwoGroups", "View: Join Editor Group with Next Group", "join-group", ""),
    ("workbench.action.moveActiveEditorGroupUp", "View: Move Editor Group Up", "shift-group-up", "Ctrl+K Up"),
    ("workbench.action.duplicateActiveEditorGroupUp", "View: Duplicate Editor Group Up", "duplicate-group-up", ""),
    ("workbench.action.moveActiveEditorGroupDown", "View: Move Editor Group Down", "shift-group-down", "Ctrl+K Down"),
    ("workbench.action.duplicateActiveEditorGroupDown", "View: Duplicate Editor Group Down", "duplicate-group-down", ""),
    ("workbench.action.moveActiveEditorGroupLeft", "View: Move Editor Group Left", "shift-group-left", "Ctrl+K Left"),
    ("workbench.action.duplicateActiveEditorGroupLeft", "View: Duplicate Editor Group Left", "duplicate-group-left", ""),
    ("workbench.action.moveActiveEditorGroupRight", "View: Move Editor Group Right", "shift-group-right", "Ctrl+K Right"),
    ("workbench.action.duplicateActiveEditorGroupRight", "View: Duplicate Editor Group Right", "duplicate-group-right", ""),
    ("workbench.action.moveEditorToSecondGroup", "View: Move Editor into Second Group", "move-index-2", "Shift+Alt+2"),
    ("workbench.action.moveEditorToThirdGroup", "View: Move Editor into Third Group", "move-index-3", "Shift+Alt+3"),
    ("workbench.action.moveEditorToFourthGroup", "View: Move Editor into Fourth Group", "move-index-4", "Shift+Alt+4"),
    ("workbench.action.moveEditorToFifthGroup", "View: Move Editor into Fifth Group", "move-index-5", "Shift+Alt+5"),
    ("workbench.action.moveEditorToSixthGroup", "View: Move Editor into Sixth Group", "move-index-6", "Shift+Alt+6"),
    ("workbench.action.moveEditorToSeventhGroup", "View: Move Editor into Seventh Group", "move-index-7", "Shift+Alt+7"),
    ("workbench.action.moveEditorToEighthGroup", "View: Move Editor into Eighth Group", "move-index-8", "Shift+Alt+8"),
];
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn commands_are_unique_and_resolve_in_both_directions() {
        let mut names = HashSet::new();
        let mut actions = HashSet::new();
        let mut ids = HashSet::new();
        for &(id, title, action, _) in COMMANDS {
            assert!(names.insert(title), "Duplicate group command {title}");
            assert!(actions.insert(action), "Duplicate group action {action}");
            assert!(ids.insert(id), "Duplicate command id {id}");
            assert_eq!(crate::app::keybindings::command_id(action, title), id);
            assert_eq!(crate::app::keybindings::palette_action(id), Some(action));
        }
        for &(title, _, _) in crate::app::commands::COMMANDS {
            assert!(!names.contains(title), "Duplicate palette entry {title}");
        }
    }
}
