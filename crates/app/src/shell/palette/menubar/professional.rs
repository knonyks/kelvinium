use super::super::super::{State, View};
use super::Item::*;
use super::{HELP, Menu};

pub const NOT_IN_KELVIN: &str = "Kelvin does not have this command yet.";

const BOARD_FILE: Menu = Menu(
    "&File",
    &[
        L("common.Control.new", "&New..."),
        L("common.Control.open", "&Open..."),
        L("pcbnew.EditorControl.appendBoard", "&Append Board..."),
        Sep,
        L("common.Control.save", "&Save"),
        L("common.Control.saveAs", "Save &As..."),
        L("common.Control.saveCopy", "Save Cop&y As..."),
        L("common.Control.revert", "&Revert"),
        Sep,
        S(
            "&Import",
            &[
                L("pcbnew.EditorControl.importNetlist", "&Netlist..."),
                L("pcbnew.EditorControl.importSpecctraSession", "&Specctra Session..."),
                L("pcbnew.InteractiveDrawing.placeImportedGraphics", "&Graphics..."),
                L("pcbnew.EditorControl.openNonKicadBoard", "&Non-KiCad Board..."),
            ],
        ),
        S(
            "&Export",
            &[
                L("pcbnew.EditorControl.exportSpecctraDSN", "&Specctra DSN..."),
                L("pcbnew.EditorControl.exportGenCAD", "&GenCAD..."),
                L("pcbnew.EditorControl.exportVRML", "&VRML..."),
                L("pcbnew.EditorControl.exportIDF", "&IDFv3..."),
                L("pcbnew.EditorControl.exportSTEP", "S&TEP..."),
                L("pcbnew.EditorControl.exportHyperlynx", "&Hyperlynx..."),
                L("pcbnew.EditorControl.exportFootprints", "&Footprints..."),
            ],
        ),
        S(
            "&Fabrication Outputs",
            &[
                L("pcbnew.EditorControl.generateGerbers", "&Gerber Files..."),
                L("pcbnew.EditorControl.generateDrillFiles", "&NC Drill Files..."),
                L("pcbnew.EditorControl.generateIPC2581File", "&IPC-2581 Files..."),
                L("pcbnew.EditorControl.generateODBPPFile", "&ODB++ Files..."),
                L("pcbnew.EditorControl.generatePosFile", "&Pick and Place Files..."),
                L("pcbnew.EditorControl.generateD356File", "IPC-D-356&A Netlist..."),
                L("pcbnew.EditorControl.generateReportFile", "&Report File..."),
            ],
        ),
        Sep,
        L("common.Control.pageSettings", "Page Set&up..."),
        L("common.Control.print", "&Print..."),
        L("common.Control.plot", "P&lot..."),
        Sep,
        Close,
    ],
);

const BOARD_EDIT: Menu = Menu(
    "&Edit",
    &[
        L("common.Interactive.undo", "&Undo"),
        L("common.Interactive.redo", "&Redo"),
        Sep,
        L("common.Interactive.cut", "Cu&t"),
        L("common.Interactive.copy", "&Copy"),
        L("common.Interactive.paste", "&Paste"),
        L("common.Interactive.pasteSpecial", "Paste Spec&ial..."),
        L("common.Interactive.duplicate", "Rubber Stam&p"),
        L("common.Interactive.delete", "&Delete"),
        Sep,
        S(
            "&Select",
            &[
                L("common.Interactive.selectAll", "&All"),
                L("pcbnew.InteractiveSelection.SelectConnection", "Connected C&opper"),
                N("All on La&yer"),
            ],
        ),
        S("D&eSelect", &[L("common.Interactive.unselectAll", "&All")]),
        S(
            "&Move",
            &[
                L("pcbnew.InteractiveRouter.Drag45Degree", "&Drag"),
                L("pcbnew.InteractiveMove.move", "&Move"),
                L("pcbnew.InteractiveEdit.moveExact", "Move Selection by &X, Y..."),
                L("pcbnew.InteractiveEdit.rotateCcw", "Rotat&e Selection..."),
                L("pcbnew.InteractiveEdit.flip", "Flip Se&lection"),
            ],
        ),
        S(
            "&Align",
            &[
                L("pcbnew.AlignAndDistribute.alignLeft", "Align &Left"),
                L("pcbnew.AlignAndDistribute.alignRight", "Align &Right"),
                L("pcbnew.AlignAndDistribute.alignTop", "Align &Top"),
                L("pcbnew.AlignAndDistribute.alignBottom", "Align &Bottom"),
                L("pcbnew.AlignAndDistribute.alignCenterX", "Align &Horizontal Centers"),
                L("pcbnew.AlignAndDistribute.alignCenterY", "Align &Vertical Centers"),
                Sep,
                L("pcbnew.AlignAndDistribute.distributeHorizontallyGaps", "Distribute H&orizontally"),
                L("pcbnew.AlignAndDistribute.distributeVerticallyGaps", "Distribute V&ertically"),
            ],
        ),
        Sep,
        L("common.Interactive.find", "&Find..."),
        S(
            "Or&igin",
            &[
                L("pcbnew.EditorControl.drillOrigin", "&Set"),
                L("pcbnew.EditorControl.drillResetOrigin", "&Reset"),
            ],
        ),
    ],
);

const BOARD_VIEW: Menu = Menu(
    "&View",
    &[
        L("common.Control.zoomFitScreen", "Fit &Document"),
        L("common.Control.zoomFitObjects", "&Fit Board"),
        L("common.Control.zoomFitSelection", "Fit &Selected"),
        L("common.Control.zoomInCenter", "Zoom &In"),
        L("common.Control.zoomOutCenter", "Zoom &Out"),
        L("common.Control.zoomTool", "&Area"),
        Sep,
        L("common.Control.show3DViewer", "&3D Layout Mode"),
        L("pcbnew.Control.flipBoard", "Fli&p Board"),
        Sep,
        S(
            "&Panels",
            &[
                L("kelvin.Shell.showSidebar", "&Projects"),
                L("common.Control.showProperties", "P&roperties"),
                L("pcbnew.Control.showLayersManager", "&View Configuration"),
                L("pcbnew.Control.showNetInspector", "&Net Inspector"),
                L("kelvin.Shell.checks", "&Messages"),
            ],
        ),
        S(
            "&Grids",
            &[
                L("common.Control.gridNext", "&Cycle Snap Grid"),
                L("common.Control.gridPrev", "Cycle Snap Grid (&Backwards)"),
                L("common.Control.toggleGrid", "&Toggle Visible Grid"),
                L("common.Control.editGrids", "Set &Snap Grid..."),
            ],
        ),
        L("common.Control.toggleUnits", "Toggle &Units"),
        L("common.Control.zoomRedraw", "&Refresh"),
    ],
);

const BOARD_PROJECT: Menu = Menu(
    "Proje&ct",
    &[
        L("common.Control.showProjectManager", "&Show Project..."),
        L("pcbnew.EditorControl.boardSetup", "Project &Options..."),
    ],
);

const BOARD_PLACE: Menu = Menu(
    "&Place",
    &[
        L("pcbnew.EditorControl.placeFootprint", "&Component..."),
        L("pcbnew.InteractiveDrawing.via", "&Via"),
        L("pcbnew.InteractiveRouter.SingleTrack", "Interactive Rou&ting"),
        L("pcbnew.InteractiveRouter.DiffPair", "&Differential Pair Routing"),
        L("pcbnew.InteractiveDrawing.zone", "Pol&ygon Pour..."),
        L("pcbnew.InteractiveDrawing.ruleArea", "&Keepout"),
        Sep,
        L("pcbnew.InteractiveDrawing.line", "&Line"),
        L("pcbnew.InteractiveDrawing.arc", "&Arc"),
        L("pcbnew.InteractiveDrawing.circle", "Full C&ircle"),
        L("pcbnew.InteractiveDrawing.rectangle", "Rectan&gle"),
        L("pcbnew.InteractiveDrawing.graphicPolygon", "Solid &Region"),
        L("pcbnew.InteractiveDrawing.text", "&String"),
        L("pcbnew.InteractiveDrawing.textbox", "Text &Frame"),
        S(
            "Di&mension",
            &[
                L("pcbnew.InteractiveDrawing.alignedDimension", "&Linear"),
                L("pcbnew.InteractiveDrawing.orthogonalDimension", "&Orthogonal"),
                L("pcbnew.InteractiveDrawing.radialDimension", "&Radial"),
                L("pcbnew.InteractiveDrawing.centerDimension", "&Center"),
                L("pcbnew.InteractiveDrawing.leader", "L&eader"),
            ],
        ),
        L("pcbnew.InteractiveDrawing.placeReferenceImage", "Imag&e..."),
    ],
);

const BOARD_DESIGN: Menu = Menu(
    "&Design",
    &[
        L("common.Control.updatePcbFromSchematic", "&Import Changes From Schematic..."),
        Sep,
        L("pcbnew.DRETool.drcRuleEditor", "&Rules..."),
        L("pcbnew.EditorControl.boardSetup", "Layer Stac&k Manager..."),
        Sep,
        L("pcbnew.GlobalEdit.editTracksAndVias", "&Classes..."),
    ],
);

const BOARD_TOOLS: Menu = Menu(
    "&Tools",
    &[
        L("pcbnew.DRCTool.runDRC", "&Design Rule Check..."),
        N("Reset Error &Markers"),
        L("common.Checker.nextMarker", "Ne&xt Violation"),
        Sep,
        S(
            "Polygon Pours",
            &[
                L("pcbnew.Control.zonesManager", "Polygon &Manager..."),
                L("pcbnew.ZoneFiller.zoneFillAll", "&Repour All"),
                L("pcbnew.ZoneFiller.zoneUnfillAll", "&Shelve All"),
            ],
        ),
        L("pcbnew.InspectionTool.InspectClearance", "&Clearance Resolution"),
        L("common.Interactive.measureTool", "Measure Dista&nce"),
        Sep,
        L("pcbnew.EditorControl.showEeschema", "Cross Probe to Sc&hematic"),
        L("pcbnew.ReannotateTool.ShowReannotateDialog", "Re-&Annotate..."),
        L("pcbnew.GlobalEdit.cleanupTracksAndVias", "Cleanup &Tracks and Vias..."),
        L("pcbnew.GlobalEdit.updateFootprints", "&Update From PCB Libraries..."),
        L("common.Control.showFootprintEditor", "&Footprint Editor"),
        Sep,
        L("common.SuiteControl.openPreferences", "&Preferences..."),
    ],
);

const BOARD_ROUTE: Menu = Menu(
    "Ro&ute",
    &[
        L("pcbnew.InteractiveRouter.SingleTrack", "&Interactive Routing"),
        L("pcbnew.InteractiveRouter.DiffPair", "Interactive &Differential Pair Routing"),
        L("pcbnew.LengthTuner.TuneSingleTrack", "Interactive &Length Tuning"),
        L("pcbnew.LengthTuner.TuneDiffPair", "Interactive Diff Pair Len&gth Tuning"),
        L("pcbnew.LengthTuner.TuneDiffPairSkew", "Interactive Diff Pair S&kew Tuning"),
        Sep,
        L("pcbnew.InteractiveRouter.SelectLayerPair", "Select La&yer Pair..."),
        L("pcbnew.InteractiveRouter.SettingsDialog", "Interactive Routing &Options..."),
    ],
);

const BOARD_REPORTS: Menu = Menu(
    "&Reports",
    &[
        L("pcbnew.InspectionTool.ShowBoardStatistics", "&Board Information..."),
        L("pcbnew.EditorControl.generateBOM", "Bill of &Materials..."),
        L("pcbnew.InspectionTool.InspectConstraints", "&Constraints Report"),
        L("common.Interactive.measureTool", "M&easure Distance"),
    ],
);

const WINDOW: Menu = Menu("&Window", &[L("kelvin.Shell.panels", "&Hide or Show All Panels")]);

pub const BOARD: &[Menu] = &[BOARD_FILE, BOARD_EDIT, BOARD_VIEW, BOARD_PROJECT, BOARD_PLACE, BOARD_DESIGN, BOARD_TOOLS, BOARD_ROUTE, BOARD_REPORTS, WINDOW, HELP];

const SCH_FILE: Menu = Menu(
    "&File",
    &[
        L("common.Control.new", "&New..."),
        L("common.Control.open", "&Open..."),
        Sep,
        L("common.Control.save", "&Save"),
        L("common.Control.saveAs", "Save &As..."),
        L("eeschema.EditorControl.saveCurrSheetCopyAs", "Save Cop&y As..."),
        L("common.Control.revert", "&Revert"),
        Sep,
        S(
            "&Import",
            &[
                L("eeschema.EditorControl.importNonKicadSchematic", "&Non-KiCad Schematic..."),
                L("eeschema.EditorControl.importFPAssignments", "&Footprint Assignments..."),
                L("eeschema.EditorControl.importGraphics", "&Graphics..."),
            ],
        ),
        S(
            "&Export",
            &[
                L("eeschema.EditorControl.exportNetlist", "&Netlist..."),
                L("eeschema.EditorControl.exportSymbolsToLibrary", "&Symbols..."),
                L("eeschema.EditorControl.drawSheetOnClipboard", "&Drawing to Clipboard"),
            ],
        ),
        Sep,
        L("common.Control.pageSettings", "Page Set&up..."),
        L("common.Control.print", "&Print..."),
        L("common.Control.plot", "Smart P&DF..."),
        Sep,
        Close,
    ],
);

const SCH_EDIT: Menu = Menu(
    "&Edit",
    &[
        L("common.Interactive.undo", "&Undo"),
        L("common.Interactive.redo", "&Redo"),
        Sep,
        L("common.Interactive.cut", "Cu&t"),
        L("common.Interactive.copy", "&Copy"),
        L("common.Interactive.copyAsText", "Copy as Te&xt"),
        L("common.Interactive.paste", "&Paste"),
        L("common.Interactive.pasteSpecial", "Smart P&aste..."),
        L("common.Interactive.duplicate", "Ru&bber Stamp"),
        L("common.Interactive.delete", "&Delete"),
        Sep,
        S("&Select", &[L("common.Interactive.selectAll", "&All")]),
        S("D&eSelect", &[L("common.Interactive.unselectAll", "&All On Current Document")]),
        S(
            "&Move",
            &[
                L("eeschema.InteractiveMove.drag", "&Drag"),
                L("eeschema.InteractiveMove.move", "&Move"),
                L("eeschema.InteractiveEdit.rotateCCW", "Rotat&e Selection"),
                L("eeschema.InteractiveEdit.rotateCW", "Rotate Selection C&lockwise"),
                L("eeschema.InteractiveEdit.mirrorH", "Mirror &X"),
                L("eeschema.InteractiveEdit.mirrorV", "Mirror &Y"),
            ],
        ),
        Sep,
        L("common.Interactive.find", "&Find Text..."),
        L("common.Interactive.findAndReplace", "R&eplace Text..."),
        L("eeschema.InteractiveEdit.breakWire", "Break &Wire"),
        L("eeschema.InteractiveEdit.changeSymbols", "C&hange Components..."),
    ],
);

const SCH_VIEW: Menu = Menu(
    "&View",
    &[
        L("common.Control.zoomFitScreen", "Fit &Document"),
        L("common.Control.zoomFitObjects", "Fit &All Objects"),
        L("common.Control.zoomFitSelection", "Fit &Selected"),
        L("common.Control.zoomInCenter", "Zoom &In"),
        L("common.Control.zoomOutCenter", "Zoom &Out"),
        L("common.Control.zoomTool", "A&rea"),
        Sep,
        S(
            "&Panels",
            &[
                L("kelvin.Shell.showSidebar", "&Projects"),
                L("common.Control.showProperties", "P&roperties"),
                L("eeschema.EditorTool.showHierarchy", "&Navigator"),
                L("eeschema.EditorControl.showNetNavigator", "N&et Navigator"),
                L("kelvin.Shell.checks", "&Messages"),
            ],
        ),
        S(
            "&Grids",
            &[
                L("common.Control.gridNext", "&Cycle Snap Grid"),
                L("common.Control.gridPrev", "Cycle Snap Grid (&Backwards)"),
                L("common.Control.toggleGrid", "&Toggle Visible Grid"),
                L("common.Control.editGrids", "Set &Snap Grid..."),
            ],
        ),
        L("common.Control.toggleUnits", "Toggle &Units"),
        L("common.Control.zoomRedraw", "Re&fresh"),
    ],
);

const SCH_PROJECT: Menu = Menu(
    "Proje&ct",
    &[
        L("eeschema.InspectionTool.runERC", "&Validate PCB Project..."),
        L("common.Control.showProjectManager", "&Show Project..."),
        L("eeschema.EditorControl.schematicSetup", "Project &Options..."),
    ],
);

const SCH_PLACE: Menu = Menu(
    "&Place",
    &[
        L("eeschema.InteractiveDrawing.placeSymbol", "&Part..."),
        L("eeschema.InteractiveDrawingLineWireBus.drawWires", "&Wire"),
        L("eeschema.InteractiveDrawingLineWireBus.drawBuses", "&Bus"),
        L("eeschema.InteractiveDrawing.placeBusWireEntry", "Bus Entr&y"),
        L("eeschema.InteractiveDrawing.placeLabel", "&Net Label"),
        L("eeschema.InteractiveDrawing.placePowerSymbol", "Power P&ort"),
        L("eeschema.InteractiveDrawing.placeHierarchicalLabel", "Po&rt"),
        L("eeschema.InteractiveDrawing.placeGlobalLabel", "Off &Sheet Connector"),
        L("eeschema.InteractiveDrawing.placeJunction", "Manual &Junction"),
        Sep,
        L("eeschema.InteractiveDrawing.drawSheet", "S&heet Symbol"),
        L("eeschema.InteractiveDrawing.placeSheetPin", "Sheet &Entry"),
        Sep,
        S(
            "Direc&tives",
            &[
                L("eeschema.InteractiveDrawing.placeNoConnect", "Generic &No ERC"),
                L("eeschema.InteractiveDrawing.placeClassLabel", "&Parameter Set"),
                L("eeschema.InteractiveDrawing.drawRuleArea", "&Blanket"),
                N("Compile Mas&k"),
            ],
        ),
        S(
            "&Drawing Tools",
            &[
                L("eeschema.InteractiveDrawingLineWireBus.drawLines", "&Line"),
                L("eeschema.InteractiveDrawing.drawArc", "&Arc"),
                L("eeschema.InteractiveDrawing.drawCircle", "&Circle"),
                L("eeschema.InteractiveDrawing.drawRectangle", "&Rectangle"),
                L("eeschema.InteractiveDrawing.drawBezier", "&Bezier"),
                L("eeschema.InteractiveDrawing.placeImage", "&Graphic..."),
                L("eeschema.InteractiveDrawing.drawTable", "&Table"),
            ],
        ),
        L("eeschema.InteractiveDrawing.placeSchematicText", "&Text String"),
        L("eeschema.InteractiveDrawing.drawTextBox", "Text &Frame"),
    ],
);

const SCH_DESIGN: Menu = Menu(
    "&Design",
    &[
        L("common.Control.updatePcbFromSchematic", "&Update PCB Document..."),
        Sep,
        L("eeschema.InteractiveDrawing.importSheet", "Create Sheet &From Sheet Symbol..."),
        L("eeschema.InteractiveDrawing.syncAllSheetsPins", "S&ynchronize Sheet Entries and Ports..."),
        Sep,
        L("eeschema.EditorControl.generateBOM", "Bill of &Materials..."),
    ],
);

const SCH_TOOLS: Menu = Menu(
    "&Tools",
    &[
        S(
            "&Annotation",
            &[
                L("eeschema.EditorControl.annotate", "&Annotate Schematics..."),
                L("eeschema.EditorControl.incrementAnnotations", "&Increment Annotations..."),
                N("R&eset Schematic Designators..."),
            ],
        ),
        Sep,
        L("eeschema.InspectionTool.runERC", "&Design Rule Check..."),
        N("Reset Error &Markers"),
        L("eeschema.EditorControl.showPcbNew", "&Cross Probe"),
        Sep,
        L("eeschema.EditorControl.assignFootprints", "&Footprint Manager..."),
        L("eeschema.InteractiveEdit.updateSymbols", "&Update From Libraries..."),
        L("eeschema.EditorControl.editSymbolFields", "Para&meter Manager..."),
        L("common.Control.showSymbolEditor", "&Symbol Editor"),
        Sep,
        L("common.SuiteControl.openPreferences", "&Preferences..."),
    ],
);

const SCH_REPORTS: Menu = Menu(
    "&Reports",
    &[
        L("eeschema.EditorControl.generateBOM", "Bill of Mater&ials..."),
        L("eeschema.EditorControl.generateBOMLegacy", "&Component Cross Reference..."),
    ],
);

const SCH_SIMULATE: Menu = Menu("&Simulate", &[L("eeschema.EditorControl.showSimulator", "&Simulation Dashboard")]);

pub const SCHEMATIC: &[Menu] = &[SCH_FILE, SCH_EDIT, SCH_VIEW, SCH_PROJECT, SCH_PLACE, SCH_DESIGN, SCH_TOOLS, SCH_REPORTS, SCH_SIMULATE, WINDOW, HELP];

pub fn bar(s: &State) -> Option<&'static [Menu]> {
    match s.ui.view {
        View::Board if s.professional => Some(BOARD),
        View::Schematic if s.professional => Some(SCHEMATIC),
        _ => None,
    }
}

const BOARD_POPUPS: &[(char, Menu)] = &[
    ('f', BOARD_FILE), ('e', BOARD_EDIT), ('v', BOARD_VIEW), ('c', BOARD_PROJECT), ('p', BOARD_PLACE), ('d', BOARD_DESIGN),
    ('t', BOARD_TOOLS), ('u', BOARD_ROUTE), ('r', BOARD_REPORTS), ('w', WINDOW), ('h', HELP),
];

const SCH_POPUPS: &[(char, Menu)] = &[
    ('f', SCH_FILE), ('e', SCH_EDIT), ('v', SCH_VIEW), ('c', SCH_PROJECT), ('p', SCH_PLACE), ('d', SCH_DESIGN),
    ('t', SCH_TOOLS), ('r', SCH_REPORTS), ('w', WINDOW), ('h', HELP),
];

pub fn popup(s: &State, key: char) -> Option<(&'static str, &'static [super::Item])> {
    let list = match s.ui.view {
        View::Board => BOARD_POPUPS,
        View::Schematic => SCH_POPUPS,
        _ => return None,
    };
    let sub = |menu: &Menu, title: &str| match menu.1.iter().find(|item| matches!(item, S(t, _) if *t == title)) {
        Some(S(t, items)) => Some((*t, *items)),
        _ => None,
    };
    let edit = if s.ui.view == View::Board { &BOARD_EDIT } else { &SCH_EDIT };
    match key {
        'a' if s.ui.view == View::Board => sub(edit, "&Align"),
        'm' => sub(edit, "&Move"),
        's' => sub(edit, "&Select"),
        'x' => sub(edit, "D&eSelect"),
        _ => list.iter().find(|(k, _)| *k == key).map(|(_, menu)| (menu.0, menu.1)),
    }
}
