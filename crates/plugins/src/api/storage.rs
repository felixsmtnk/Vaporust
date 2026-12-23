//! What a plugin saves: `storage_get`, `storage_set`, `storage_get_json`, `storage_set_json`,
//! `storage_has`, `storage_delete`, `storage_keys`, `storage_clear`, `storage_size`.

use super::{Res, ToScript, api, cut, from_json, to_json};
use crate::host::Shared;
use rhai::{Array, Dynamic, Engine};
use std::collections::BTreeMap;

const MAX_KEYS: usize = 200;
/// Characters in a key.
const MAX_KEY: usize = 100;
/// Characters in a value. Longer text is cut, longer JSON refused: a cut one could not be read.
const MAX_VALUE: usize = 16 * 1024;
/// Bytes of all keys and values.
const MAX_TOTAL: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Storage {
    saved: BTreeMap<String, String>,
    changed: bool,
}

impl Storage {
    pub fn new(saved: BTreeMap<String, String>) -> Self {
        Self { saved, changed: false }
    }

    /// Everything, if something changed since the last call.
    pub fn changed(&mut self) -> Option<BTreeMap<String, String>> {
        std::mem::take(&mut self.changed).then(|| self.saved.clone())
    }

    fn size(&self) -> usize {
        self.saved.iter().map(|(k, v)| k.len() + v.len()).sum()
    }

    fn set(&mut self, key: &str, value: String) -> Res<()> {
        let key = cut(key, MAX_KEY);
        let old = self.saved.get(&key);
        if old == Some(&value) {
            return Ok(());
        }
        if old.is_none() && self.saved.len() >= MAX_KEYS {
            return Err(format!("storage is limited to {MAX_KEYS} keys").into());
        }
        if self.size() - old.map_or(0, |v| key.len() + v.len()) + key.len() + value.len() > MAX_TOTAL {
            return Err("storage is full (1 MB)".into());
        }
        self.saved.insert(key, value);
        self.changed = true;
        Ok(())
    }
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "storage_get"[Storage] = |h, key: &str| -> Dynamic { Ok(h.storage.saved.get(key).to_script()) }
        "storage_set"[Storage] = |h, key: &str, value: Dynamic| -> () { h.storage.set(key, cut(&value.to_string(), MAX_VALUE)) }
        "storage_get_json"[Storage] = |h, key: &str| -> Dynamic {
            // Text saved with storage_set is no JSON: nothing, as for a missing key.
            Ok(h.storage.saved.get(key).and_then(|v| serde_json::from_str(v).ok()).map_or(Dynamic::UNIT, from_json))
        }
        "storage_set_json"[Storage] = |h, key: &str, value: Dynamic| -> () {
            let text = to_json(&value).to_string();
            if text.chars().count() > MAX_VALUE {
                return Err(format!("that value is too big to save (at most {MAX_VALUE} characters as JSON)").into());
            }
            h.storage.set(key, text)
        }
        "storage_has"[Storage] = |h, key: &str| -> bool { Ok(h.storage.saved.contains_key(key)) }
        "storage_delete"[Storage] = |h, key: &str| -> bool {
            let gone = h.storage.saved.remove(key).is_some();
            h.storage.changed |= gone;
            Ok(gone)
        }
        "storage_keys"[Storage] = |h| -> Array { Ok(h.storage.saved.keys().map(|k| k.to_script()).collect()) }
        "storage_clear"[Storage] = |h| -> () {
            h.storage.changed |= !h.storage.saved.is_empty();
            h.storage.saved.clear();
            Ok(())
        }
        "storage_size"[Storage] = |h| -> i64 { Ok(h.storage.size() as i64) }
    }
}
