//! The functions scripts can call.

use crate::host::{Request, Shared, Status};
use crate::View;
use rhai::{Array, Dynamic, Engine, EvalAltResult};
use serde_json::Value as Json;

pub(crate) mod achievements;
pub(crate) mod downloads;
pub(crate) mod items;
pub(crate) mod library;
pub(crate) mod storage;
pub(crate) mod store;
pub(crate) mod timers;
pub(crate) mod web;

pub(crate) use rhai::Map;

/// What `api_version()` answers: scripts check it before using newer functions.
const API_VERSION: i64 = 1;

/// The answer of a function; an error stops the hook and is shown at the plugin.
pub(crate) type Res<T> = Result<T, Box<EvalAltResult>>;

/// Functions for scripts: name, permission if it needs one, parameters after the host.
macro_rules! api {
    ($engine:ident, $host:ident; $($name:literal $([$need:ident])? = |$h:ident $(, $arg:ident: $t:ty)*| -> $out:ty $body:block)*) => {$({
        let shared = $host.clone();
        $engine.register_fn($name, move |$($arg: $t),*| -> $crate::api::Res<$out> {
            let $h = &mut *shared.borrow_mut();
            $($h.need($crate::Permission::$need)?;)?
            $body
        });
    })*};
}
pub(crate) use api;

/// A map for a script.
macro_rules! object {
    ($($key:literal: $value:expr),* $(,)?) => {
        [$(($key, $crate::api::ToScript::to_script($value))),*].into_iter().map(|(k, v)| (k.into(), v)).collect::<$crate::api::Map>()
    };
}
pub(crate) use object;

/// Values as scripts see them: every number is an i64 or f64, nothing is `()`.
pub(crate) trait ToScript {
    fn to_script(self) -> Dynamic;
}

macro_rules! to_script {
    ($($t:ty => |$x:ident| $value:expr,)*) => {$(
        impl ToScript for $t {
            fn to_script(self) -> Dynamic {
                let $x = self;
                $value.into()
            }
        }
    )*};
}

to_script! {
    Dynamic => |x| x,
    Map => |x| x,
    bool => |x| x,
    i64 => |x| x,
    f64 => |x| x,
    u8 => |x| x as i64,
    u32 => |x| x as i64,
    &u32 => |x| *x as i64,
    u64 => |x| i64::try_from(x).unwrap_or(i64::MAX),
    usize => |x| x as i64,
    &str => |x| x,
    String => |x| x,
    &String => |x| x.as_str(),
}

impl<T: ToScript> ToScript for Option<T> {
    fn to_script(self) -> Dynamic {
        self.map_or(Dynamic::UNIT, T::to_script)
    }
}

impl<'a, T> ToScript for &'a Option<T>
where
    &'a T: ToScript,
{
    fn to_script(self) -> Dynamic {
        self.as_ref().to_script()
    }
}

impl<T: ToScript> ToScript for Vec<T> {
    fn to_script(self) -> Dynamic {
        Dynamic::from_array(self.into_iter().map(T::to_script).collect())
    }
}

impl<'a, T> ToScript for &'a Vec<T>
where
    &'a T: ToScript,
{
    fn to_script(self) -> Dynamic {
        Dynamic::from_array(self.iter().map(ToScript::to_script).collect())
    }
}

/// A game's number from a script.
pub(crate) fn app(id: i64) -> Res<u32> {
    u32::try_from(id).map_err(|_| format!("{id} is not a game's number").into())
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// JSON to script values.
pub(crate) fn from_json(v: Json) -> Dynamic {
    match v {
        Json::Null => Dynamic::UNIT,
        Json::Bool(b) => b.into(),
        Json::Number(n) => n.as_i64().map_or_else(|| n.as_f64().unwrap_or(0.0).into(), Dynamic::from),
        Json::String(s) => s.into(),
        Json::Array(a) => Dynamic::from_array(a.into_iter().map(from_json).collect()),
        Json::Object(o) => Dynamic::from_map(o.into_iter().map(|(k, v)| (k.into(), from_json(v))).collect()),
    }
}

pub(crate) fn to_json(d: &Dynamic) -> Json {
    if d.is_unit() {
        Json::Null
    } else if let Ok(b) = d.as_bool() {
        b.into()
    } else if let Ok(i) = d.as_int() {
        i.into()
    } else if let Ok(f) = d.as_float() {
        f.into()
    } else if let Ok(a) = d.as_array_ref() {
        a.iter().map(to_json).collect()
    } else if let Ok(m) = d.as_map_ref() {
        Json::Object(m.iter().map(|(k, v)| (k.to_string(), to_json(v))).collect())
    } else {
        d.to_string().into()
    }
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    let h = host.clone();
    e.on_print(move |s| h.borrow_mut().log(s));
    let h = host.clone();
    e.on_debug(move |s, _, _| h.borrow_mut().log(s));

    e.register_fn("now", || now() as i64);
    e.register_fn("api_version", || API_VERSION);
    e.register_fn("platform", || "windows");
    e.register_fn("json_string", |v: Dynamic| to_json(&v).to_string());
    e.register_fn("json_parse", |text: &str| -> Res<Dynamic> { serde_json::from_str(text).map(from_json).map_err(|e| format!("bad JSON: {e}").into()) });

    api! { e, host;
        "log" = |h, line: &str| -> () { h.log(line); Ok(()) }
        "log_warn" = |h, line: &str| -> () { h.log(&format!("warning: {line}")); Ok(()) }
        "log_error" = |h, line: &str| -> () { h.log(&format!("error: {line}")); Ok(()) }
        "plugin_info" = |h| -> Map { Ok(h.info.clone()) }
        "view_mode" = |h| -> &'static str { Ok(if h.view == View::BigPicture { "bigpicture" } else { "window" }) }
        "language" = |h| -> String { Ok(h.snapshot.language.clone()) }
        "me"[AccountRead] = |h| -> Dynamic {
            Ok(h.snapshot.me.as_ref().map(|(id, name, status)| object! {"steam_id": id.to_string(), "name": name, "status": status}).to_script())
        }
        "friends"[FriendsRead] = |h| -> Array {
            let friend = |(id, name, status, game): &(u64, String, String, Option<String>)| object! {"steam_id": id.to_string(), "name": name, "status": status, "game": game}.into();
            Ok(h.snapshot.friends.iter().map(friend).collect())
        }
        "notify"[Notifications] = |h, text: &str| -> () { h.act(Request::Notify(cut(text, 300))) }
        "copy"[Clipboard] = |h, text: &str| -> () { h.act(Request::Copy(cut(text, 10_000))) }
        "set_status"[StatusWrite] = |h, status: &str| -> () {
            let status = match status {
                "online" => Status::Online,
                "away" => Status::Away,
                "busy" => Status::Busy,
                "invisible" => Status::Invisible,
                other => return Err(format!("unknown status '{other}'").into()),
            };
            h.act(Request::SetStatus(status))
        }
        "send_message"[ChatWrite] = |h, to: &str, text: &str| -> () {
            let id: u64 = to.parse().map_err(|_| "steam_id must be a number in a string")?;
            if !h.snapshot.friends.iter().any(|f| f.0 == id) {
                return Err("can only message people on your friends list".into());
            }
            h.act(Request::SendMessage(id, cut(text, 2000)))
        }
        "navigate" = |h, page: &str, arg: Dynamic| -> () {
            if !["store", "library", "community", "profile", "downloads", "settings"].contains(&page) && !page.starts_with("plugin:") {
                return Err(format!("unknown page '{page}'").into());
            }
            h.act(Request::Navigate(page.into(), (!arg.is_unit()).then(|| arg.to_string())))
        }
    }
    library::register(e, host);
    achievements::register(e, host);
    downloads::register(e, host);
    store::register(e, host);
    items::register(e, host);
    timers::register(e, host);
    storage::register(e, host);
    web::register(e, host);
}

fn cut(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

/// Limits over the last minute: forget what is older.
pub(crate) fn within_a_minute(t: &std::time::Instant) -> bool {
    t.elapsed().as_secs() < 60
}

