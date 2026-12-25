use rune::{Chord, KeyPlatform, Keybind};

pub const POPUP_KEYS: &[char] = &['f', 'e', 'v', 'c', 'p', 'd', 't', 'u', 'r', 'w', 'h', 'a', 'm', 's', 'x'];

pub const KEYS: &[(&str, &str)] = &[
    ("common.Control.open", "mod+o"),
    ("common.Control.save", "mod+s"),
    ("common.Control.saveAs", "mod+shift+s"),
    ("common.Control.print", "mod+p"),
    ("common.Interactive.undo", "mod+z"),
    ("common.Interactive.redo", "mod+y"),
    ("common.Interactive.copy", "mod+c"),
    ("common.Interactive.cut", "mod+x"),
    ("common.Interactive.paste", "mod+v"),
    ("common.Interactive.pasteSpecial", "mod+shift+v"),
    ("common.Interactive.duplicate", "mod+r"),
    ("common.Interactive.delete", "delete"),
    ("common.Interactive.selectAll", "mod+a"),
    ("common.Interactive.find", "mod+f"),
    ("common.Interactive.findAndReplace", "mod+h"),
    ("common.Interactive.findNext", "f3"),
    ("common.Interactive.findNextMarker", "mod+shift+f3"),
    ("common.Interactive.measureTool", "mod+m"),
    ("common.Control.zoomInCenter", "pageup"),
    ("common.Control.zoomIn", "pageup"),
    ("common.Control.zoomOutCenter", "pagedown"),
    ("common.Control.zoomOut", "pagedown"),
    ("common.Control.zoomFitObjects", "mod+pagedown"),
    ("common.Control.zoomRedraw", "end"),
    ("common.Control.zoomCenter", "home"),
    ("common.Control.toggleUnits", "q, mod+q"),
    ("common.Control.gridNext", "g"),
    ("common.Control.gridPrev", "shift+g"),
    ("common.Control.toggleGrid", "mod+shift+g"),
    ("common.Control.editGrids", "mod+g"),
    ("common.Control.showProperties", "f11"),
    ("common.Control.cursorUpFast", "shift+up"),
    ("common.Control.cursorDownFast", "shift+down"),
    ("common.Control.cursorLeftFast", "shift+left"),
    ("common.Control.cursorRightFast", "shift+right"),
    ("common.Control.show3DViewer", "3"),
    ("eeschema.InteractiveDrawingLineWireBus.drawWires", "mod+w"),
    ("eeschema.InteractiveEdit.rotateCCW", "space"),
    ("eeschema.InteractiveEdit.rotateCW", "shift+space"),
    ("eeschema.InteractiveEdit.mirrorH", "x"),
    ("eeschema.InteractiveEdit.mirrorV", "y"),
    ("eeschema.EditorControl.clearHighlight", "shift+c"),
    ("pcbnew.InteractiveRouter.SingleTrack", "mod+w"),
    ("pcbnew.InteractiveEdit.rotateCcw", "space"),
    ("pcbnew.InteractiveEdit.rotateCw", "shift+space"),
    ("pcbnew.InteractiveEdit.mirrorHoriontally", "x"),
    ("pcbnew.InteractiveEdit.mirrorVertically", "y"),
    ("pcbnew.Control.flipBoard", "mod+f"),
    ("pcbnew.Control.layerNext", "plus, *"),
    ("pcbnew.Control.layerPrev", "minus"),
    ("pcbnew.Control.showLayersManager", "l"),
    ("pcbnew.EditorControl.clearHighlight", "shift+c"),
    ("pcbnew.InteractiveSelection.SelectConnection", "mod+h"),
    ("pcbnew.InteractiveRouter.CycleRouterMode", "shift+r"),
    ("pcbnew.InteractiveRouter.PlaceVia", "2"),
    ("pcbnew.InteractiveRouter.UndoLastSegment", "backspace"),
    ("pcbnew.EditorControl.trackWidthInc", "shift+w"),
    ("pcbnew.EditorControl.viaSizeInc", "shift+v"),
];

pub fn spec(id: &str) -> Option<&'static str> {
    KEYS.iter().find(|(name, _)| *name == id).map(|(_, spec)| *spec)
}

pub fn popup_chords() -> Vec<Chord> {
    POPUP_KEYS.iter().flat_map(|key| Keybind::new(&key.to_string()).chords().to_vec()).collect()
}

pub fn without(keys: Keybind, taken: &[Chord]) -> Keybind {
    let platform = KeyPlatform::current();
    let kept: Vec<Chord> = keys.chords_on(platform).iter().filter(|chord| !taken.contains(chord)).cloned().collect();
    Keybind::default().on_chords(platform, &kept)
}
