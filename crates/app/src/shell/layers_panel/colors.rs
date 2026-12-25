// Port of KiCad 10.0.8 common/dialogs/panel_color_settings.cpp (New Theme), pcbnew/dialogs/panel_pcbnew_color_settings.cpp
// (m_validLayers), eeschema/dialogs/panel_eeschema_color_settings.cpp (g_excludedLayers, m_validLayers), common/widgets/color_swatch.cpp (GetNewSwatchColor) and pcbnew/widgets/appearance_controls.cpp
// (OnColorSwatchChanged, onReadOnlySwatch).

use std::collections::HashMap;
use std::sync::Arc;

use kelvin_engine::project::env_vars::stock_data_dir;
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;
use kelvin_engine::settings::color_settings::{COLOR_BUILTIN_CLASSIC, COLOR_BUILTIN_DEFAULT};
use kelvin_engine::settings::settings_manager::SettingsManager;
use rune::{Align, El, Side};

use super::super::inspector::color::{self, Host, Picker};
use super::super::{State, View};
use super::appearance::Tab;
use crate::theme::LayerPalette;
use crate::theme::schematic::sheet_colors;
use crate::shell::feedback::Kind;

pub type Theme = Arc<HashMap<i32, Color4d>>;

pub const USER: &str = "user";
pub const USER_FOOTPRINTS: &str = "user_footprints";

#[derive(Clone)]
pub struct ThemeFile {
    pub key: String,
    pub name: String,
    pub builtin: Option<LayerPalette>,
    pub read_only: bool,
    pub colors: Theme,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeChoice {
    pub palette: LayerPalette,
    pub file: Option<String>,
    pub name: String,
}

pub fn theme_files(settings: Option<std::path::PathBuf>) -> Vec<ThemeFile> {
    let mut manager = SettingsManager::new(settings.clone().unwrap_or_default());
    if settings.is_some() {
        manager.stock_colors_path = stock_data_dir().map(|dir| dir.join("colors"));
        manager.load_all_color_settings();
    }
    manager
        .get_color_settings_list()
        .into_iter()
        .map(|theme| {
            let builtin = match theme.filename.as_str() {
                COLOR_BUILTIN_DEFAULT => Some(LayerPalette::KiCad),
                COLOR_BUILTIN_CLASSIC => Some(LayerPalette::KiCadClassic),
                _ => None,
            };
            let colors = if builtin.is_some() { Theme::default() } else { Arc::new(theme.values.colors.clone()) };
            ThemeFile { key: theme.filename.clone(), name: theme.values.name().to_owned(), builtin, read_only: theme.values.read_only, colors }
        })
        .collect()
}

fn manager() -> Option<SettingsManager> {
    user_settings_dir().map(SettingsManager::new)
}

fn writer() -> Option<SettingsManager> {
    manager().filter(|_| !crate::dialogs::practice())
}

pub fn load_user_theme() -> Option<Theme> {
    load_theme(USER)
}

pub fn load_footprint_theme() -> Option<Theme> {
    load_theme(USER_FOOTPRINTS)
}

fn load_theme(name: &str) -> Option<Theme> {
    let mut manager = manager()?;
    if !manager.color_settings_path().join(format!("{name}.json")).exists() {
        return None;
    }
    Some(Arc::new(manager.get_color_settings(name).values.colors.clone()))
}

fn create_footprint_theme(current: &HashMap<i32, Color4d>) -> Option<Theme> {
    let mut manager = writer()?;
    let directory = manager.color_settings_path();
    let settings = manager.add_new_color_settings(USER_FOOTPRINTS);
    settings.values.set_name("User");
    settings.values.read_only = false;
    for layer in valid_layers() {
        if let Some(color) = current.get(&layer) {
            settings.values.set_color(layer, color.clone());
        }
    }
    std::fs::create_dir_all(&directory).ok()?;
    settings.save_to_file(Some(&directory), false);
    Some(Arc::new(settings.values.colors.clone()))
}

fn store_footprint_color(layer: i32, color: Color4d) -> Option<Theme> {
    let mut manager = writer()?;
    manager.get_color_settings(USER_FOOTPRINTS).values.set_color(layer, color);
    manager.save_color_settings(USER_FOOTPRINTS, "board").ok()?;
    Some(Arc::new(manager.get_color_settings(USER_FOOTPRINTS).values.colors.clone()))
}

fn user_theme_file_is_read() -> bool {
    !rune::is_headless() && !cfg!(test)
}

pub fn load_override_item_colors() -> bool {
    user_theme_file_is_read() && manager().is_some_and(|mut manager| read_override_item_colors(&mut manager))
}

pub(crate) fn read_override_item_colors(manager: &mut SettingsManager) -> bool {
    manager.color_settings_path().join(format!("{USER}.json")).exists() && manager.get_color_settings(USER).values.override_sch_item_colors
}

fn store_override_item_colors(on: bool) -> std::io::Result<()> {
    if user_theme_file_is_read()
        && let Some(mut manager) = writer()
    {
        return write_override_item_colors(&mut manager, on);
    }
    Ok(())
}

pub(crate) fn write_override_item_colors(manager: &mut SettingsManager, on: bool) -> std::io::Result<()> {
    if manager.color_settings_path().join(format!("{USER}.json")).exists() {
        manager.get_color_settings(USER).values.override_sch_item_colors = on;
        manager.save_color_settings(USER, "schematic")?;
    }
    Ok(())
}

pub(crate) fn valid_layers() -> impl Iterator<Item = i32> {
    let excluded = [
        LAYER_VIAS,
        LAYER_VIA_THROUGH,
        LAYER_VIA_BLIND,
        LAYER_VIA_BURIED,
        LAYER_VIA_MICROVIA,
        LAYER_FOOTPRINTS_FR,
        LAYER_FOOTPRINTS_BK,
        LAYER_FP_VALUES,
        LAYER_FP_REFERENCES,
        LAYER_TRACKS,
        LAYER_FP_TEXT,
        GAL_LAYER_ID_START + 6,
        GAL_LAYER_ID_START + 7,
        GAL_LAYER_ID_START + 9,
        GAL_LAYER_ID_START + 10,
        GAL_LAYER_ID_START + 14,
        GAL_LAYER_ID_START + 20,
        LAYER_PAD_PLATEDHOLES,
        LAYER_PAD_HOLEWALLS,
        LAYER_GP_OVERLAY,
        LAYER_DRAW_BITMAPS,
        LAYER_MARKER_SHADOWS,
    ];
    let past_bitmask = [
        LAYER_LOCKED_ITEM_SHADOW,
        LAYER_CONFLICTS_SHADOW,
        LAYER_BOARD_OUTLINE_AREA,
        LAYER_PAGE_LIMITS,
        LAYER_DRC_WARNING,
        LAYER_DRC_EXCLUSION,
        NETNAMES_LAYER_ID_START,
        LAYER_PAD_NETNAMES,
    ];
    (0..PCB_LAYER_ID_COUNT).chain((GAL_LAYER_ID_START..GAL_LAYER_ID_BITMASK_END).filter(move |id| !excluded.contains(id))).chain(past_bitmask)
}

pub(crate) fn valid_schematic_layers() -> impl Iterator<Item = i32> {
    let excluded = [LAYER_NOTES_BACKGROUND, LAYER_DANGLING, LAYER_NET_COLOR_HIGHLIGHT, LAYER_GROUP];
    (SCH_LAYER_ID_START..SCH_LAYER_ID_END).filter(move |layer| !excluded.contains(layer))
}

pub(crate) fn valid_gerber_layers() -> impl Iterator<Item = i32> {
    (GERBVIEW_LAYER_ID_START..GERBVIEW_LAYER_ID_START + GERBER_DRAWLAYERS_COUNT).chain(LAYER_DCODES..GERBVIEW_LAYER_ID_END)
}

fn namespace_of(layer: i32) -> &'static str {
    if (SCH_LAYER_ID_START..SCH_LAYER_ID_END).contains(&layer) {
        "schematic"
    } else if (GERBVIEW_LAYER_ID_START..GERBVIEW_LAYER_ID_END).contains(&layer) {
        "gerbview"
    } else {
        "board"
    }
}

fn create_user_theme(current: &HashMap<i32, Color4d>) -> Option<Theme> {
    let mut manager = writer()?;
    let directory = manager.color_settings_path();
    let settings = manager.add_new_color_settings(USER);
    settings.values.set_name("User");
    settings.values.read_only = false;
    for layer in valid_layers().chain(valid_schematic_layers()).chain(valid_gerber_layers()) {
        if let Some(color) = current.get(&layer) {
            settings.values.set_color(layer, color.clone());
        }
    }
    std::fs::create_dir_all(&directory).ok()?;
    settings.save_to_file(Some(&directory), false);
    Some(Arc::new(settings.values.colors.clone()))
}

pub fn restore_user_theme(file: &str, before: Option<&Theme>) -> std::io::Result<()> {
    let Some(mut manager) = writer() else { return Ok(()) };
    restore_user_theme_in(&mut manager, file, before)
}

pub(crate) fn restore_user_theme_in(manager: &mut SettingsManager, file: &str, before: Option<&Theme>) -> std::io::Result<()> {
    match before {
        Some(theme) => {
            manager.get_color_settings(file).values.colors = (**theme).clone();
            let mut first_error: Option<std::io::Error> = None;
            for namespace in ["board", "schematic", "gerbview"] {
                if let Err(error) = manager.save_color_settings(file, namespace) {
                    first_error.get_or_insert(error);
                }
            }
            match first_error {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
        None => std::fs::remove_file(manager.color_settings_path().join(format!("{file}.json"))).or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) }),
    }
}

fn store_color(file: &str, layer: i32, color: Color4d) -> Option<Theme> {
    let mut manager = writer()?;
    manager.get_color_settings(file).values.set_color(layer, color);
    manager.save_color_settings(file, namespace_of(layer)).ok()?;
    Some(Arc::new(manager.get_color_settings(file).values.colors.clone()))
}

fn default_color(file: &str, layer: i32) -> Color4d {
    manager().map_or(Color4d::UNSPECIFIED, |mut manager| manager.get_color_settings(file).values.get_default_color(layer))
}

pub fn swatch_key(layer: i32) -> String {
    format!("swatch{layer}")
}

pub fn overlay(s: &State) -> Option<El> {
    let picker = s.ui.layer_picker.as_ref()?;
    if s.preferences.is_some() || !s.ui.panels || !s.ui.layers_open || s.ui.view != View::Board {
        return None;
    }
    let row = match picker.host {
        Host::Layer(layer) => match s.appearance.tab {
            Tab::Layers => format!("layer{layer}"),
            Tab::Objects | Tab::Nets => format!("object{layer}"),
        },
        Host::Net(code) => format!("net-row-{code}"),
        Host::Class(at) => format!("netclass-row-{}", super::nets::class_names(s).get(at)?),
        _ => return None,
    };
    Some(color::view(picker, &s.theme).anchored_fit(row, Side::Right, Align::Start, 12.0).modal(true, |s: &mut State| s.ui.layer_picker = None))
}

impl State {
    pub fn board_theme(&self) -> Option<Theme> {
        (self.ui.layer_colors == LayerPalette::User).then(|| self.ui.user_theme.clone()).flatten()
    }

    pub fn layer_palettes(&self) -> Vec<LayerPalette> {
        LayerPalette::ALL.into_iter().chain(self.ui.user_theme.is_some().then_some(LayerPalette::User)).collect()
    }

    pub fn theme_choices(&self) -> Vec<ThemeChoice> {
        let kelvin = ThemeChoice { palette: LayerPalette::Kelvin, file: None, name: LayerPalette::Kelvin.name().to_owned() };
        let listed = self.ui.theme_files.iter().map(|theme| match theme.builtin {
            Some(palette) => ThemeChoice { palette, file: None, name: palette.name().to_owned() },
            None => ThemeChoice { palette: LayerPalette::User, file: Some(theme.key.clone()), name: theme.name.clone() },
        });
        std::iter::once(kelvin).chain(listed).collect()
    }

    pub fn theme_chosen_now(&self, choice: &ThemeChoice) -> bool {
        choice.palette == self.ui.layer_colors && choice.file.as_ref().is_none_or(|file| *file == self.ui.user_theme_file)
    }

    pub fn theme_file(&self, key: &str) -> Option<&ThemeFile> {
        self.ui.theme_files.iter().find(|theme| theme.builtin.is_none() && theme.key == key)
    }

    pub fn chosen_theme_is_read_only(&self) -> bool {
        self.ui.layer_colors == LayerPalette::User && self.theme_file(&self.ui.user_theme_file).is_some_and(|theme| theme.read_only)
    }

    pub fn choose_theme_file(&mut self, key: &str) -> bool {
        let Some(colors) = self.theme_file(key).map(|theme| theme.colors.clone()) else { return false };
        self.ui.user_theme_file = key.to_owned();
        self.ui.user_theme = Some(colors);
        self.ui.layer_colors = LayerPalette::User;
        true
    }

    pub fn refresh_theme_files(&mut self) {
        self.ui.theme_files = theme_files(user_settings_dir());
        if self.ui.layer_colors == LayerPalette::User
            && let Some(colors) = self.theme_file(&self.ui.user_theme_file).map(|theme| theme.colors.clone())
        {
            self.ui.user_theme = Some(colors);
        }
    }

    pub fn press_swatch(&mut self, layer: i32) {
        let Some(theme) = self.board_theme().filter(|_| !self.chosen_theme_is_read_only()) else {
            self.say(Kind::Refusal { near: None }, "Read-only color theme", "The current color theme is read-only. Create a new theme in Layer Display Options to enable color editing.");
            return;
        };
        let current = theme.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, default_color(&self.ui.user_theme_file, layer), Host::Layer(layer))));
    }

    pub fn apply_layer_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Layer(layer) = picker.host else { return };
        match store_color(&self.ui.user_theme_file, layer, picker.color()) {
            Some(theme) => {
                self.ui.user_theme = Some(theme);
                self.refresh_theme_files();
                self.show_layers();
                self.rebuild_sheet();
                self.sync_gerber_theme();
                self.refresh_preference_colors();
            }
            None => self.say(Kind::Refusal { near: None }, "Layer colors", "The color theme could not be written."),
        }
    }

    pub fn override_item_colors(&self) -> bool {
        self.sheets.as_ref().is_some_and(|sheets| sheets.override_item_colors)
    }

    pub fn toggle_override_item_colors(&mut self) {
        let Some(sheets) = self.sheets.as_mut() else { return };
        sheets.override_item_colors = !sheets.override_item_colors;
        let on = sheets.override_item_colors;
        let stored = store_override_item_colors(on);
        self.rebuild_sheet();
        if self.preferences.is_some() {
            self.refresh_preference_colors();
        }
        match stored {
            Ok(()) => self.say(Kind::Mode, "Override individual item colors", if on { "On. The colors of the theme replace the colors of single items." } else { "Off. Items keep their own colors." }),
            Err(error) => self.say(Kind::Refusal { near: None }, "Override individual item colors", format!("The setting could not be saved: {error}")),
        }
    }

    pub fn new_footprint_theme(&mut self) {
        let current = match self.footprint_theme_chosen() {
            Some(theme) => (*theme).clone(),
            None => self.footprint_palette().board().theme(),
        };
        match create_footprint_theme(&current) {
            Some(theme) => {
                self.ui.footprint_theme = Some(theme);
                self.refresh_theme_files();
                self.choose_footprint_theme();
            }
            None => self.say(Kind::Refusal { near: None }, "Layer colors", "The color theme could not be written."),
        }
    }

    pub fn press_footprint_swatch(&mut self, layer: i32) {
        let Some(theme) = self.footprint_theme_chosen() else {
            self.say(Kind::Refusal { near: None }, "Read-only color theme", "The color theme of the footprint editor is read-only. Create a new theme to enable color editing.");
            return;
        };
        let current = theme.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, default_color(USER, layer), Host::FootprintLayer(layer))));
    }

    pub fn apply_footprint_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::FootprintLayer(layer) = picker.host else { return };
        match store_footprint_color(layer, picker.color()) {
            Some(theme) => {
                self.ui.footprint_theme = Some(theme);
                self.refresh_preference_colors();
                self.redraw_footprint();
            }
            None => self.say(Kind::Refusal { near: None }, "Layer colors", "The color theme could not be written."),
        }
    }

    pub fn open_theme_folder(&mut self) {
        let Some(folder) = theme_folder(user_settings_dir()) else {
            self.say(Kind::Refusal { near: None }, "Open Theme Folder", "The folder of the color themes is not known.");
            return;
        };
        if !rune::is_headless() && !cfg!(test) {
            crate::project_manager::files::open_in_system(folder.as_os_str());
        }
    }

    pub fn new_color_theme(&mut self) {
        let mut current = match self.board_theme() {
            Some(theme) => (*theme).clone(),
            None => self.ui.layer_colors.board().theme(),
        };
        current.extend(sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()));
        current.extend(self.gerbview.theme.clone());
        match create_user_theme(&current) {
            Some(theme) => {
                self.ui.user_theme = Some(theme);
                self.ui.user_theme_file = USER.to_owned();
                self.ui.layer_colors = LayerPalette::User;
                self.refresh_theme_files();
                self.show_layers();
                self.rebuild_sheet();
                self.sync_gerber_theme();
                self.refresh_preference_colors();
                self.say(Kind::Info, "Layer colors", "User. Double click a layer's swatch to change its color.");
            }
            None => self.say(Kind::Refusal { near: None }, "Layer colors", "The color theme could not be written."),
        }
    }
}

pub fn theme_folder(settings: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    settings.map(|dir| dir.join("colors"))
}
