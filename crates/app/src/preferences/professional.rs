use std::path::Path;

use serde_json::{Value, json};

use crate::dialogs::session_only;

pub const CLASSIC_FLAG: &str = "--classic-ui";

pub fn load(dir: &Path) -> bool {
    crate::kelvin_json::read(dir).pointer("/ui/professional").and_then(Value::as_bool).unwrap_or(false)
}

pub fn save(dir: &Path, on: bool) -> std::io::Result<()> {
    crate::kelvin_json::update(dir, |settings| settings["ui"]["professional"] = json!(on)).map_err(std::io::Error::other)
}

pub fn at_start() -> bool {
    !session_only() && !std::env::args().any(|argument| argument == CLASSIC_FLAG) && kelvin_engine::project::user_settings_dir().is_some_and(|dir| load(&dir))
}

impl crate::shell::State {
    pub fn preferences_professional(&mut self, on: bool) {
        if let Some(dir) = crate::shell::keymap::session_settings_dir()
            && let Err(error) = save(&dir, on)
        {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, "The interface choice was not saved", error.to_string());
            return;
        }
        if let Some(open) = self.preferences.as_mut() {
            open.professional.0 = on;
        }
    }

    pub fn restart_for_interface(&mut self) {
        crate::shell::leaving::restart_for_interface(self);
    }
}

pub(crate) fn session_settings_professional(running: bool) -> bool {
    crate::shell::keymap::session_settings_dir().map_or(running, |dir| load(&dir))
}
