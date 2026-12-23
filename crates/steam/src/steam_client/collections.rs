//! Collections of the library ("Favorites", "Hidden", those of the user). They live in Steam's cloud;
//! a change goes there at once, so nothing is kept here.

use super::rpc::service_cloudconfigstore::{
    CCloudConfigStore_Download_Request, CCloudConfigStore_Entry, CCloudConfigStore_NamespaceData,
    CCloudConfigStore_NamespaceVersion, CCloudConfigStore_Upload_Request,
};
use super::*;
use serde_json::{Value, json};

/// The part of the cloud where they are, and how their names begin there.
const NAMESPACE: u32 = 1;
const PREFIX: &str = "user-collections.";

#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    /// "favorite", "hidden", or "uc-..." for those of the user.
    pub id: String,
    pub name: String,
    pub added: Vec<u32>,
    /// Games Steam's filter gives and the user threw out.
    pub removed: Vec<u32>,
    /// Steam puts games here by these rules.
    pub filter: Option<Value>,
    /// Everything Steam wrote, so that what we do not know stays.
    raw: Value,
}

#[derive(Debug, Clone)]
pub enum CollectionChange {
    /// Put a game in or take it out.
    Put { id: String, app: u32, inside: bool },
    Create { name: String, app: Option<u32> },
    Rename { id: String, name: String },
    Delete { id: String },
}

impl Collection {
    fn new(id: &str, name: &str) -> Self {
        Self::read(id, json!({ "id": id, "name": name, "added": [], "removed": [] }))
    }

    fn read(id: &str, raw: Value) -> Self {
        let apps = |key: &str| raw[key].as_array().into_iter().flatten().filter_map(|n| u32::try_from(n.as_u64()?).ok()).collect();
        Self {
            id: id.to_string(),
            name: raw["name"].as_str().unwrap_or_default().to_string(),
            added: apps("added"),
            removed: apps("removed"),
            filter: raw.get("filterSpec").filter(|f| !f.is_null()).cloned(),
            raw,
        }
    }

    /// The two that every account has.
    pub fn is_builtin(&self) -> bool {
        matches!(self.id.as_str(), "favorite" | "hidden")
    }

    pub fn contains(&self, app: u32) -> bool {
        self.added.contains(&app) && !self.removed.contains(&app)
    }

    fn put(&mut self, app: u32, inside: bool) {
        let (to, from) = if inside { (&mut self.added, &mut self.removed) } else { (&mut self.removed, &mut self.added) };
        from.retain(|&a| a != app);
        if !to.contains(&app) {
            to.push(app);
        }
    }

    /// As Steam keeps it. None: deleted.
    fn entry(id: &str, collection: Option<&Self>) -> CCloudConfigStore_Entry {
        let mut entry = CCloudConfigStore_Entry::new();
        entry.set_key(format!("{PREFIX}{id}"));
        match collection {
            Some(c) => {
                let mut raw = c.raw.clone();
                raw["name"] = c.name.clone().into();
                raw["added"] = c.added.clone().into();
                raw["removed"] = c.removed.clone().into();
                entry.set_value(raw.to_string());
            }
            None => entry.set_is_deleted(true),
        }
        entry
    }
}

/// The collections in the answer of Steam. Those without a name are not collections: Steam does not show
/// them either (early versions of Vaporust copied its notes, "NewContentRollup_...", under this prefix).
fn collections_of(entries: &[CCloudConfigStore_Entry]) -> Vec<Collection> {
    let live = entries.iter().filter(|e| !e.is_deleted());
    live.filter_map(|e| {
        let id = e.key().strip_prefix(PREFIX)?;
        let raw: Value = serde_json::from_str(e.value()).ok().filter(Value::is_object)?;
        Some(Collection::read(id, raw)).filter(|c| c.is_builtin() || !c.name.trim().is_empty())
    })
    .collect()
}

/// Make a change and tell which collection it touched.
fn apply(list: &mut Vec<Collection>, change: &CollectionChange) -> Result<String> {
    let named = |name: &str| Some(name.trim().to_string()).filter(|n| !n.is_empty()).context("a collection needs a name");
    // Dynamic ones only Steam itself changes.
    let find = |list: &[Collection], id: &str| {
        let i = list.iter().position(|c| c.id == id).with_context(|| format!("there is no collection {id} any more"))?;
        if list[i].filter.is_some() { bail!("the collection \"{}\" is filled by Steam", list[i].name) }
        Ok(i)
    };
    match change {
        CollectionChange::Put { id, app, inside } => {
            let builtin = [("favorite", "Favorites"), ("hidden", "Hidden")].into_iter().find(|(b, _)| b == id);
            // They appear in the cloud with the first game.
            if let Some((id, name)) = builtin.filter(|_| list.iter().all(|c| c.id != *id)) {
                list.push(Collection::new(id, name));
            }
            let i = find(list, id)?;
            list[i].put(*app, *inside);
            Ok(id.clone())
        }
        CollectionChange::Create { name, app } => {
            let id = format!("uc-{:08x}", rand::random::<u32>());
            let mut new = Collection::new(&id, &named(name)?);
            new.added.extend(*app);
            list.push(new);
            Ok(id)
        }
        CollectionChange::Rename { id, name } => {
            let i = find(list, id)?;
            list[i].name = named(name)?;
            Ok(id.clone())
        }
        CollectionChange::Delete { id } => {
            let i = find(list, id)?;
            if list[i].is_builtin() {
                bail!("Steam always keeps this collection");
            }
            list.remove(i);
            Ok(id.clone())
        }
    }
}

impl SteamClient {
    pub async fn collections(&self) -> Result<Vec<Collection>> {
        Ok(self.collections_now().await?.1)
    }

    async fn collections_now(&self) -> Result<(u64, Vec<Collection>)> {
        let mut which = CCloudConfigStore_NamespaceVersion::new();
        which.set_enamespace(NAMESPACE);
        // Everything, not the changes since some version.
        which.set_version(0);
        let mut request = CCloudConfigStore_Download_Request::new();
        request.versions.push(which);
        let answer = self.require_connection()?.service_method(request).await.context("Steam did not show the collections")?;
        let data = answer.data.iter().find(|d| d.enamespace() == NAMESPACE);
        Ok(data.map_or_else(Default::default, |d| (d.version(), collections_of(&d.entries))))
    }

    /// Change one collection and return all of them. If Steam was changing them at the same moment, the
    /// change is made once more to the new list.
    pub async fn change_collections(&self, change: &CollectionChange) -> Result<Vec<Collection>> {
        let mut again = true;
        loop {
            let (version, mut list) = self.collections_now().await?;
            let id = apply(&mut list, change)?;
            let mut data = CCloudConfigStore_NamespaceData::new();
            data.set_enamespace(NAMESPACE);
            data.set_version(version);
            data.entries.push(Collection::entry(&id, list.iter().find(|c| c.id == id)));
            let mut request = CCloudConfigStore_Upload_Request::new();
            request.data.push(data);
            match self.require_connection()?.service_method(request).await {
                Ok(_) => return Ok(list),
                Err(NetworkError::ApiError(e)) if again => {
                    tracing::debug!("the collections changed meanwhile: {e:?}");
                    again = false;
                }
                Err(e) => return Err(e).context("Steam did not save the collections"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, value: &str) -> CCloudConfigStore_Entry {
        let mut e = CCloudConfigStore_Entry::new();
        e.set_key(key.into());
        e.set_value(value.into());
        e
    }

    fn put(id: &str, app: u32, inside: bool) -> CollectionChange {
        CollectionChange::Put { id: id.into(), app, inside }
    }

    #[test]
    fn unknown_things_of_steam_stay() {
        let raw = r#"{"id":"uc-1","name":"RPG","added":[10,20],"removed":[20],"new":{"x":1}}"#;
        let mut list = collections_of(&[entry("user-collections.uc-1", raw), entry("showcases.1", "{}"), entry("user-collections.bad", "["), entry("user-collections.NewContentRollup_730", r#"{"id":"NewContentRollup_730","name":"","added":[]}"#)]);
        assert_eq!(list.len(), 1);
        assert!(list[0].contains(10) && !list[0].contains(20));
        assert_eq!(apply(&mut list, &put("uc-1", 20, true)).unwrap(), "uc-1");
        let sent = Collection::entry("uc-1", Some(&list[0]));
        assert_eq!(sent.key(), "user-collections.uc-1");
        let sent: Value = serde_json::from_str(sent.value()).unwrap();
        assert_eq!(sent, json!({"id":"uc-1","name":"RPG","added":[10,20],"removed":[],"new":{"x":1}}));
    }

    #[test]
    fn changes() {
        let mut list = Vec::new();
        apply(&mut list, &put("favorite", 70, true)).unwrap();
        assert!(list[0].contains(70) && list[0].is_builtin());
        apply(&mut list, &put("favorite", 70, false)).unwrap();
        assert_eq!((list[0].added.as_slice(), list[0].removed.as_slice()), (&[][..], &[70][..]));
        assert!(apply(&mut list, &CollectionChange::Delete { id: "favorite".into() }).is_err());

        let id = apply(&mut list, &CollectionChange::Create { name: " Mine ".into(), app: Some(5) }).unwrap();
        assert_eq!((list[1].name.as_str(), list[1].added.as_slice()), ("Mine", &[5][..]));
        apply(&mut list, &CollectionChange::Rename { id: id.clone(), name: "New".into() }).unwrap();
        assert!(apply(&mut list, &CollectionChange::Rename { id: id.clone(), name: " ".into() }).is_err());
        assert_eq!(list[1].name, "New");
        apply(&mut list, &CollectionChange::Delete { id: id.clone() }).unwrap();
        assert!(list.len() == 1 && Collection::entry(&id, None).is_deleted());
        assert!(apply(&mut list, &put(&id, 5, true)).is_err());
    }

    #[test]
    fn what_steam_fills_is_not_touched() {
        let raw = r#"{"id":"uc-2","name":"Free","added":[],"removed":[],"filterSpec":{"filterGroups":[]}}"#;
        let mut list = collections_of(&[entry("user-collections.uc-2", raw)]);
        assert!(list[0].filter.is_some() && apply(&mut list, &put("uc-2", 5, true)).is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Live, only reading: what every collection entry of the cloud holds.
    #[test]
    #[ignore]
    fn collections_live() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            for k in c.collections().await.unwrap() {
                println!("{} | {:?} | +{} -{} | filter {} | {}", k.id, k.name, k.added.len(), k.removed.len(), k.filter.is_some(), k.raw.to_string().chars().take(120).collect::<String>());
            }
        });
    }
}
