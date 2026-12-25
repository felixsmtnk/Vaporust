//! Library and connection: the owned games cache, the encrypted login, the connection probe.

use super::*;

/// Own game list cache - a separate file per account.
/// The library is taken from it when there is no connection to Steam.
pub(crate) fn library_cache_file(steam_id: u64) -> Option<std::path::PathBuf> {
    let base = if crate::portable::enabled() { crate::portable::data_dir() } else { crate::portable::normal_dir() };
    base.map(|d| d.join(format!("library_{steam_id}.json")))
}

/// Write the cache only while the response belongs to the current login (under the state lock):
/// a late response for the previous account must not get into the new one's cache.
pub(crate) fn save_library_cache(st: &Shared, steam_id: Option<u64>, games: &[steam::core::models::OwnedGame]) {
    let Some(p) = steam_id.and_then(library_cache_file) else { return };
    let Some(_guard) = lock_current(st) else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec(games) {
        let _ = crate::util::write_atomic(&p, &b);
    }
}

/// The account's game list cache (for working offline).
pub(crate) fn load_library_cache(steam_id: Option<u64>) -> Vec<steam::core::models::OwnedGame> {
    steam_id
        .and_then(library_cache_file)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub(crate) async fn load_owned(client: &mut SteamClient, st: &Shared, ctx: &egui::Context) {
    upd(st, ctx, |s| s.message = tr!("Загружаю библиотеку...", "Loading the library...").into());
    match client.fetch_owned_games().await {
        Ok(games) => {
            save_library_cache(st, client.steam_id(), &games);
            upd(st, ctx, |s| {
                s.message.clear();
                s.owned = Arc::new(games);
                s.busy = false;
            })
        }
        Err(e) => upd(st, ctx, |s| {
            s.message = trf!("Не удалось получить список игр: {e:#}", "Could not get the game list: {e:#}");
            s.busy = false;
        }),
    }
    // Family library: an error does not affect the rest (the account may not be in a family).
    if let Ok(family) = client.fetch_family_shared_apps().await {
        upd(st, ctx, |s| s.family = Arc::new(family));
    }
    if let Some(me) = client.steam_id() {
        if let Ok(r) = client.parental_rules(me).await {
            upd(st, ctx, |s| s.restricted = r.enabled);
        }
    }
}

/// Every 20 s check whether Steam is reachable (a connection to steamcommunity.com:443). Two
/// failures in a row - offline mode, as when starting without network: the "No connection to Steam" bar,
/// and offline_tick in the UI tries to log in again once a minute. Previously Vaporust noticed
/// a lost internet connection only after a restart.
pub(crate) fn start_link_probe(st: &Shared, ctx: &egui::Context) {
    let gen = PROBE_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let (st, ctx) = (st.clone(), ctx.clone());
    tokio::spawn(async move {
        let mut fails = 0;
        loop {
            tokio::time::sleep(crate::lite::secs(20, 60)).await;
            if PROBE_GEN.load(Ordering::Relaxed) != gen {
                return;
            }
            // Behind a proxy a direct connection says nothing about Steam: no check then.
            if steam::core::config::LauncherConfig::load().await.is_ok_and(|c| c.proxy.url.as_deref().is_some_and(|u| !u.trim().is_empty())) {
                continue;
            }
            // Several Steam addresses: one blocked site (a firewall, a provider) is not "no connection".
            let mut ok = false;
            for host in ["steamcommunity.com:443", "store.steampowered.com:443", "api.steampowered.com:443"] {
                if tokio::time::timeout(std::time::Duration::from_secs(5), tokio::net::TcpStream::connect(host)).await.is_ok_and(|r| r.is_ok()) {
                    ok = true;
                    break;
                }
            }
            if ok {
                fails = 0;
                continue;
            }
            fails += 1;
            if fails < 2 || PROBE_GEN.load(Ordering::Relaxed) != gen {
                continue;
            }
            let mut went = false;
            upd(&st, &ctx, |s| {
                if s.account.is_some() {
                    s.offline = true;
                    s.offline_reason = tr!("Нет подключения к интернету", "No internet connection").into();
                    s.account = None;
                    went = true;
                }
            });
            if went {
                crate::errlog::write(tr!("сеть", "network"), tr!("связь со Steam пропала (проверка соединения)", "connection to Steam lost (connection check)"));
            }
            return;
        }
    });
}

/// Did the login fail because of the network, not the login itself? With a saved login, any error of an
/// unknown kind counts as a network one unless its words say that Steam refused.
pub(crate) async fn network_failure(e: &anyhow::Error) -> bool {
    use steam::core::error::ErrorKind as K;
    let kind = steam::core::error::classify(e).kind;
    if matches!(kind, K::Offline | K::NetworkTimeout | K::Timeout) {
        return true;
    }
    if matches!(kind, K::AuthRequired | K::LoginDenied | K::LoginExpired | K::AccessDenied) {
        return false;
    }
    let has_session = steam::core::config::load_session()
        .await
        .is_ok_and(|s| s.account_name.is_some() && s.refresh_token.is_some());
    let text = format!("{e:#}").to_lowercase();
    let auth_text = ["invalid", "expired", "revoked", "denied", "access"].iter().any(|w| text.contains(w));
    has_session && !auth_text
}

/// Learn what the apps are called.
pub(crate) async fn add_names(client: &SteamClient, ids: Vec<u32>, st: &Shared, ctx: &egui::Context) {
    let Ok(infos) = client.app_infos(&ids).await else { return };
    let names: Vec<_> = infos.into_iter().filter_map(|(id, info)| Some((id, info.name()?))).collect();
    if !names.is_empty() {
        upd(st, ctx, |s| Arc::make_mut(&mut s.app_names).extend(names));
    }
}
