//! Looking at Steam's own pages and Web API answers while writing the code that reads them
//! (development only, read only: GET requests of the own session).
//! VAPORUST_DUMP=<folder> VAPORUST_URLS=<file> cargo test probe_live -- --ignored --nocapture
//! Lines of the file: "<name> <address>" or "<name> api:<Interface/Method/v1>?key=value&...";
//! {me} is the number of the account.

#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn probe_live() {
        let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap());
        let list = std::fs::read_to_string(std::env::var("VAPORUST_URLS").unwrap()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap().to_string();
            let web = crate::webapi::web_session(&c).await.unwrap();
            for line in list.lines().filter(|l| !l.trim().is_empty()) {
                let (name, url) = line.trim().split_once(' ').unwrap();
                let url = url.trim().replace("{me}", &me);
                let (file, text) = if let Some(api) = url.strip_prefix("api:") {
                    let (method, query) = api.split_once('?').unwrap_or((api, ""));
                    let args: Vec<(&str, String)> = query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k, v.to_string())).collect();
                    let r = crate::webapi::get(&c, method, &args).await;
                    (format!("{name}.json"), r.map(|v| serde_json::to_string_pretty(&v).unwrap()))
                } else {
                    (format!("{name}.html"), web.get_text(&url).await.map_err(|e| format!("{e:#}")))
                };
                match text {
                    Ok(t) => {
                        println!("{name}: {} bytes", t.len());
                        std::fs::write(dir.join(file), t).unwrap();
                    }
                    Err(e) => println!("{name}: {e}"),
                }
            }
        });
    }
}
