//! Steam collections (library categories): "Favorites", "Hidden" and custom ones.
//!
//! Dynamic collections (by filter) are not changed - only shown.

use steam::steam_client::{Collection, CollectionChange, SteamClient};
use eframe::egui;

#[derive(Clone, Debug)]
pub struct Coll {
    pub id: String,
    /// Display name ("Избранное" instead of Favorites and so on).
    pub name: String,
    pub apps: Vec<u32>,
    pub dynamic: bool,
    /// A dynamic collection's filters (its games are worked out in the library), games added and
    /// removed by hand.
    pub filter: Option<crate::dynfilter::DynamicFilter>,
    pub added: Vec<u32>,
    pub removed: Vec<u32>,
}

pub enum CollCmd {
    Load,
    /// Add (true) or remove a game from a collection.
    Toggle { id: String, appid: u32, add: bool },
    /// Create a collection and add a game to it right away (if any).
    Create { name: String, appid: Option<u32> },
    /// Rename an own collection.
    Rename { id: String, name: String },
    /// Delete an own collection (games stay in the library).
    Delete { id: String },
}

fn visible(list: Vec<Collection>) -> Vec<Coll> {
    let mut out: Vec<Coll> = list
        .into_iter()
        .map(|c| Coll {
            apps: c.added.iter().copied().filter(|a| c.contains(*a)).collect(),
            dynamic: c.filter.is_some(),
            filter: c.filter.as_ref().and_then(crate::dynfilter::DynamicFilter::parse),
            name: match c.id.as_str() {
                "favorite" => tr!("Избранное", "Favorites").into(),
                "hidden" => tr!("Скрытые", "Hidden").into(),
                _ => c.name,
            },
            id: c.id,
            added: c.added,
            removed: c.removed,
        })
        .collect();
    // Favorites first, Hidden last, custom ones alphabetically in between.
    let rank = |c: &Coll| match c.id.as_str() {
        "favorite" => 0,
        "hidden" => 2,
        _ => 1,
    };
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

fn es<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

async fn run(client: &SteamClient, cmd: CollCmd) -> Result<Vec<Coll>, String> {
    let change = match cmd {
        CollCmd::Load => return client.collections().await.map(visible).map_err(es),
        CollCmd::Toggle { id, appid, add } => CollectionChange::Put { id, app: appid, inside: add },
        CollCmd::Create { name, appid } => CollectionChange::Create { name, app: appid },
        CollCmd::Rename { id, name } => CollectionChange::Rename { id, name },
        CollCmd::Delete { id } => CollectionChange::Delete { id },
    };
    client.change_collections(&change).await.map(visible).map_err(es)
}

/// One collection change at a time: the answers come back in the order of the clicks.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn handle(client: &SteamClient, cmd: CollCmd, st: &crate::net::Shared, ctx: &egui::Context) {
    let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
    // Bound to the login: the answer of a previous account is not written.
    crate::net::spawn_session(async move {
        let res = {
            let _turn = ONE_AT_A_TIME.lock().await;
            run(&c, cmd).await
        };
        if crate::net::stale_task() {
            return;
        }
        let mut s = st.lock().unwrap();
        match res {
            Ok(list) => {
                s.collections = Some(list);
                s.collections_error = None;
            }
            Err(e) => s.collections_error = Some(trf!("Коллекции: {e}", "Collections: {e}")),
        }
        drop(s);
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod live {
    use super::*;

    /// Live test on the account: a temporary collection is created, renamed and deleted.
    /// Other collections are not changed.
    #[test]
    #[ignore]
    fn rename_delete_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let before = run(&c, CollCmd::Load).await.unwrap();
            let names = |v: &[Coll]| v.iter().map(|c| (c.id.clone(), c.name.clone(), c.apps.len())).collect::<Vec<_>>();
            let list = run(&c, CollCmd::Create { name: "Vaporust test".into(), appid: Some(70) }).await.unwrap();
            let t = list.iter().find(|c| c.name == "Vaporust test").expect("created").id.clone();
            let list = run(&c, CollCmd::Rename { id: t.clone(), name: "Vaporust test 2".into() }).await.unwrap();
            assert!(list.iter().any(|c| c.id == t && c.name == "Vaporust test 2"), "renamed");
            let list = run(&c, CollCmd::Delete { id: t.clone() }).await.unwrap();
            assert!(!list.iter().any(|c| c.id == t), "deleted");
            // Reload from the cloud: the temporary one is gone, the others are as they were.
            let after = run(&c, CollCmd::Load).await.unwrap();
            assert_eq!(names(&before), names(&after));
            println!("collections: {}, all in place", after.len());
        });
    }
}
