//! Plugins: small scripts of the user, each a folder with two files.
//!
//! ```text
//! plugins/friend-alerts/
//!   plugin.toml   id, name, version, permissions, perhaps a page
//!   main.rhai     the script
//! ```
//!
//! Scripts are written in [Rhai](https://rhai.rs). They reach nothing but the functions in `api`: no
//! files, no programs, no network of their own. Every function checks the permission the user gave,
//! and a script that computes for too long is cut off.
//!
//! The functions, hooks, events and widgets are those of SteamInRust, so its plugins work here too;
//! they are described in its docs/plugin-api.md (github.com/madonchik123/SteamInRust). Trades are the
//! exception: Vaporust gives plugins none. The API and the examples come from there (MIT, see LICENSE).

mod api;
mod examples;
mod host;
mod manifest;
mod widgets;

#[cfg(test)]
mod tests;

pub use api::achievements::{Achievement, AchievementWatch};
pub use api::downloads::{DownloadInfo, DownloadWatch};
pub use api::items::InventoryItem;
pub use api::library::GameInfo;
pub use api::store::{StoreApp, StoreHit, StorePrice, wishlist_changes};
pub use api::web::{MAX_TIMEOUT, site_allowed};
pub use examples::install_examples;
pub use host::{HostEvent, Request, Snapshot, Status, View};
pub use manifest::{Manifest, Page, Permission, discover};
pub use widgets::{ChartKind, Tone, Widget};

use host::Shared;
use rhai::{AST, Array, Dynamic, Engine, ImmutableString, Map, Scope};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Steps a script may take in one go.
const MAX_OPERATIONS: u64 = 2_000_000;
/// The longest one hook may run. Steps alone are no limit: one step may be a call that makes a list of
/// the whole library.
const MAX_TIME: Duration = Duration::from_secs(1);
/// A plugin that ran over a limit this many times in a row is turned off: it would stall the window
/// again and again.
const MAX_OVERRUNS: u8 = 3;

/// An item a plugin adds to a game's page or to a friend's menu.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub id: String,
    pub text: String,
}

pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    /// What went wrong last, for the list of plugins.
    pub error: Option<String>,
    engine: Engine,
    /// The script, while the plugin runs.
    script: Option<AST>,
    scope: Scope<'static>,
    host: Shared,
    /// When the hook running now has to end.
    deadline: Rc<Cell<Instant>>,
    overruns: u8,
    /// When `on_tick` last ran (Unix seconds).
    last_tick: u64,
}

impl Plugin {
    /// Read a plugin's folder. The script itself is read when the plugin starts.
    pub fn load(dir: &Path) -> Result<Plugin, String> {
        let manifest = Manifest::read(dir)?;
        let host = Shared::default();
        let deadline = Rc::new(Cell::new(Instant::now()));
        let mut engine = Engine::new();
        engine.set_max_operations(MAX_OPERATIONS);
        engine.set_max_call_levels(32);
        engine.set_max_expr_depths(64, 32);
        engine.set_max_variables(500);
        // These count all that is inside a value: a list of thousands of games with their pictures or a big
        // inventory has to fit.
        engine.set_max_string_size(4 << 20);
        engine.set_max_array_size(100_000);
        engine.set_max_map_size(500_000);
        engine.disable_symbol("eval");
        engine.disable_symbol("import");
        let end = deadline.clone();
        engine.on_progress(move |step| (step % 8 == 0 && Instant::now() > end.get()).then_some(Dynamic::UNIT));
        api::register(&mut engine, &host);
        Ok(Plugin { manifest, dir: dir.to_path_buf(), error: None, engine, script: None, scope: Scope::new(), host, deadline, overruns: 0, last_tick: 0 })
    }

    pub fn is_running(&self) -> bool {
        self.script.is_some()
    }

    /// Start the script, if the user approved everything it asks for. `saved` is its storage.
    pub fn start(&mut self, approved: &BTreeSet<Permission>, saved: BTreeMap<String, String>) {
        self.stop();
        if let Err(e) = self.try_start(approved, saved) {
            self.host.borrow_mut().shut();
            self.error = Some(e);
        }
    }

    fn try_start(&mut self, approved: &BTreeSet<Permission>, saved: BTreeMap<String, String>) -> Result<(), String> {
        if let Some(missing) = self.manifest.permissions.iter().find(|p| !approved.contains(p)) {
            return Err(format!("unapproved permission '{}'", missing.key()));
        }
        let script = self.manifest.read_script(&self.dir)?;
        self.host.borrow_mut().open(&self.manifest, saved);
        let script = self.engine.compile(script).map_err(|e| e.to_string())?;
        self.scope = Scope::new();
        self.deadline.set(Instant::now() + MAX_TIME);
        self.engine.run_ast_with_scope(&mut self.scope, &script).map_err(|e| self.explain(&e))?;
        self.script = Some(script);
        self.error = None;
        self.overruns = 0;
        self.call("on_load", ());
        Ok(())
    }

    /// Stop the script. `on_unload()` runs first and may still save; then its timers and web requests
    /// are forgotten and its permissions end.
    pub fn stop(&mut self) {
        self.call("on_unload", ());
        self.script = None;
        self.host.borrow_mut().shut();
    }

    fn explain(&self, e: &rhai::EvalAltResult) -> String {
        match e.unwrap_inner() {
            rhai::EvalAltResult::ErrorTerminated(..) => format!("ran longer than {} s", MAX_TIME.as_secs()),
            _ => e.to_string(),
        }
    }

    /// Whether the script has this hook.
    pub fn defines(&self, hook: &str) -> bool {
        self.params(hook).is_some()
    }

    /// How many parameters a hook takes, if the script has it.
    fn params(&self, hook: &str) -> Option<usize> {
        self.script.as_ref()?.iter_functions().find(|f| f.name == hook).map(|f| f.params.len())
    }

    fn call(&mut self, hook: &str, args: impl rhai::FuncArgs) -> Option<Dynamic> {
        if !self.defines(hook) {
            return None;
        }
        self.host.borrow_mut().begin_hook();
        self.deadline.set(Instant::now() + MAX_TIME);
        match self.engine.call_fn::<Dynamic>(&mut self.scope, self.script.as_ref()?, hook, args) {
            Ok(v) => {
                self.overruns = 0;
                Some(v)
            }
            Err(e) => {
                use rhai::EvalAltResult::{ErrorTerminated, ErrorTooManyOperations};
                let mut text = format!("{hook}(): {}", self.explain(&e));
                self.overruns = if matches!(e.unwrap_inner(), ErrorTerminated(..) | ErrorTooManyOperations(..)) { self.overruns + 1 } else { 0 };
                if self.overruns >= MAX_OVERRUNS {
                    text += "; turned off, it takes too long every time";
                    self.script = None;
                }
                let mut host = self.host.borrow_mut();
                host.log(&format!("error: {text}"));
                if self.script.is_none() {
                    host.shut();
                }
                self.error = Some(text);
                None
            }
        }
    }

    /// What the script may look at from now on.
    pub fn set_snapshot(&self, s: Rc<Snapshot>) {
        self.host.borrow_mut().snapshot = s;
    }

    /// Something happened: `on_event(name, data)`, if the plugin may know of it.
    pub fn event(&mut self, e: &HostEvent) {
        let (name, needs, data) = e.describe();
        if needs.is_none_or(|p| self.host.borrow().need(p).is_ok()) {
            self.call("on_event", (ImmutableString::from(name), data));
        }
    }

    pub fn has_page(&self) -> bool {
        self.manifest.page.is_some()
    }

    /// Whether the plugin's page belongs in Big Picture too.
    pub fn in_bigpicture(&self) -> bool {
        self.is_running() && self.manifest.page.as_ref().is_some_and(|p| p.bigpicture)
    }

    /// The widgets of the page: `page()`, or in Big Picture `bigpicture_page()` if there is one.
    pub fn page(&mut self, view: View) -> Vec<Widget> {
        self.host.borrow_mut().view = view;
        let hook = if view == View::BigPicture && self.defines("bigpicture_page") { "bigpicture_page" } else { "page" };
        self.call(hook, ()).map(widgets::read).unwrap_or_default()
    }

    pub fn click(&mut self, id: &str) {
        self.call("on_click", (id.to_string(),));
    }

    pub fn input(&mut self, id: &str, text: &str) {
        self.call("on_input", (id.to_string(), text.to_string()));
    }

    pub fn toggle(&mut self, id: &str, on: bool) {
        self.call("on_toggle", (id.to_string(), on));
    }

    /// Something was picked in a list or in tabs. A script without `on_select` gets `on_input`.
    pub fn select(&mut self, id: &str, value: &str) {
        let hook = if self.defines("on_select") { "on_select" } else { "on_input" };
        self.call(hook, (id.to_string(), value.to_string()));
    }

    /// A slider was moved. A script without `on_slider` gets the number as text in `on_input`.
    pub fn slider(&mut self, id: &str, value: f64) {
        if self.defines("on_slider") {
            self.call("on_slider", (id.to_string(), value));
        } else {
            self.input(id, &value.to_string());
        }
    }

    /// Buttons for a game's page.
    pub fn game_actions(&mut self, app_id: u32) -> Vec<MenuItem> {
        self.call("game_actions", (app_id as i64,)).map(menu_items).unwrap_or_default()
    }

    pub fn game_action(&mut self, id: &str, app_id: u32) {
        self.call("on_game_action", (id.to_string(), app_id as i64));
    }

    /// Items for a friend's menu.
    pub fn friend_menu(&mut self, steam_id: u64) -> Vec<MenuItem> {
        self.call("friend_menu", (steam_id.to_string(),)).map(menu_items).unwrap_or_default()
    }

    pub fn friend_menu_click(&mut self, id: &str, steam_id: u64) {
        self.call("on_friend_menu", (id.to_string(), steam_id.to_string()));
    }

    /// The answer to a web request, once: `on_http(id, status, body)`, with the headers as a fourth
    /// parameter if the script takes one. Status 0 means no answer came, and `body` says why.
    pub fn http_done(&mut self, id: u64, status: u16, body: String, headers: Vec<(String, String)>) {
        if !self.host.borrow_mut().in_flight.remove(&id) {
            return;
        }
        if self.params("on_http") == Some(4) {
            let headers: Map = headers.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
            self.call("on_http", (id.to_string(), status as i64, body, headers));
        } else {
            self.call("on_http", (id.to_string(), status as i64, body));
        }
    }

    /// Run `on_tick` and the timers that are due at `now` (Unix seconds). Tells whether anything ran.
    pub fn tick(&mut self, now: u64) -> bool {
        if !self.is_running() {
            return false;
        }
        let mut ran = false;
        if let Some(every) = self.manifest.tick {
            // The first tick comes one period after the start; a clock set back starts the period anew.
            if self.last_tick == 0 || now < self.last_tick {
                self.last_tick = now;
            } else if now - self.last_tick >= every {
                self.last_tick = now;
                self.call("on_tick", ());
                ran = true;
            }
        }
        let due = self.host.borrow_mut().timers.due(now);
        for id in &due {
            self.call("on_timer", (id.to_string(),));
        }
        ran || !due.is_empty()
    }

    /// When the next timer is due (Unix seconds).
    pub fn next_timer(&self) -> Option<u64> {
        self.host.borrow().timers.next()
    }

    /// What the script asked for since the last call.
    pub fn drain(&self) -> Vec<Request> {
        std::mem::take(&mut self.host.borrow_mut().asked)
    }

    /// The last lines the script wrote, the newest last.
    pub fn logs(&self) -> Vec<String> {
        self.host.borrow().logs.iter().cloned().collect()
    }

    /// What the script saved, if that changed since the last call.
    pub fn take_storage(&self) -> Option<BTreeMap<String, String>> {
        self.host.borrow_mut().storage.changed()
    }
}

fn menu_items(d: Dynamic) -> Vec<MenuItem> {
    let item = |v: Dynamic| {
        let m = v.try_cast::<Map>()?;
        let text = |k: &str| m.get(k).map(|v| v.to_string()).filter(|s| !s.is_empty());
        Some(MenuItem { id: text("id")?, text: text("text")?.chars().take(60).collect() })
    };
    d.try_cast::<Array>().unwrap_or_default().into_iter().filter_map(item).take(8).collect()
}
