//! Closed betas: a code opens a branch the servers otherwise do not mention, and its files.

use super::rpc::Numbered;
use super::*;
use crate::core::kv::parse;
use std::sync::Mutex;
use steam_vent_proto::steammessages_clientserver_2::{CMsgClientCheckAppBetaPassword, CMsgClientCheckAppBetaPasswordResponse};
use steam_vent_proto::steammessages_clientserver_appinfo::{CMsgClientPICSPrivateBetaRequest, CMsgClientPICSPrivateBetaResponse};

/// A branch opened by a code. `key` stands for the code from now on (hex); the code itself is not kept.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OpenedBeta {
    pub branch: String,
    pub key: String,
    pub description: String,
}

/// The opened branches of the games, as the program told us.
static OPENED: Mutex<Vec<(u32, OpenedBeta)>> = Mutex::new(Vec::new());

/// Tell which closed branches the account opened: what is asked about these games includes them.
pub fn set_opened_betas(list: Vec<(u32, OpenedBeta)>) {
    *OPENED.lock().unwrap_or_else(|e| e.into_inner()) = list;
}

/// Versions of closed branches: to which branch they belong and the key of the branch.
static VERSIONS: Mutex<Vec<(u64, String, String)>> = Mutex::new(Vec::new());

pub(super) fn branch_of(manifest: u64) -> Option<(String, String)> {
    let list = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
    list.iter().find(|v| v.0 == manifest).map(|v| (v.1.clone(), v.2.clone()))
}

pub(super) fn opened(app: u32) -> Vec<OpenedBeta> {
    OPENED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|o| o.0 == app).map(|o| o.1.clone()).collect()
}

/// Is this branch of the game opened with a code?
pub fn beta_is_open(app: u32, branch: &str) -> bool {
    opened(app).iter().any(|b| b.branch == branch)
}

impl SteamClient {
    /// The branches a code opens; empty - the code is wrong.
    pub async fn check_beta_code(&self, app: u32, code: &str) -> Result<Vec<OpenedBeta>> {
        let mut request = CMsgClientCheckAppBetaPassword::new();
        request.set_app_id(app);
        request.set_betapassword(code.trim().to_string());
        let answer: Numbered<CMsgClientCheckAppBetaPasswordResponse, 5451> =
            self.require_connection()?.job(Numbered::<_, 5450>(request)).await.context("Steam did not check the code")?;
        let answer = answer.0;
        Ok(answer
            .betapasswords
            .iter()
            .filter(|_| answer.eresult() == 1)
            .map(|b| OpenedBeta { branch: b.betaname().to_string(), key: b.betapassword().to_string(), description: b.betadescription().to_string() })
            .filter(|b| !b.branch.is_empty())
            .collect())
    }

    /// What the information about the game says of a closed branch: its build and its files.
    pub(super) async fn private_depots(&self, app: u32, beta: &OpenedBeta) -> Result<Vdf> {
        let connection = self.require_connection()?;
        let key = hex::decode(&beta.key).context("a damaged key of the beta")?;
        let ask = async |token: Option<u64>| -> Result<Vdf> {
            let mut request = CMsgClientPICSPrivateBetaRequest::new();
            request.set_appid(app);
            request.access_token = token;
            request.set_beta_name(beta.branch.clone());
            request.set_password_hash(key.clone());
            let answer: Numbered<CMsgClientPICSPrivateBetaResponse, 8908> =
                connection.job(Numbered::<_, 8907>(request)).await.context("Steam did not answer about the beta")?;
            if answer.0.eresult() != 1 {
                bail!("Steam does not show the beta (code {})", answer.0.eresult());
            }
            parse(answer.0.depot_section())
        };
        let section = match ask(None).await {
            Ok(section) => section,
            Err(e) => ask(Some(super::appinfo::access_token(connection, app).await.map_err(|_| e)?)).await?,
        };
        let mut known = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
        for manifest in versions(&section, &beta.branch) {
            known.retain(|v| v.0 != manifest);
            known.push((manifest, beta.branch.clone(), beta.key.clone()));
        }
        Ok(section)
    }
}

type Vdf = steam_vdf_parser::Vdf<'static>;

/// The manifests of the branch in a section "depots".
fn versions(section: &Vdf, branch: &str) -> Vec<u64> {
    let rows = section.value().as_obj().into_iter().flat_map(|o| o.values());
    rows.filter_map(|row| row.get_path(&["manifests", branch])).filter_map(|m| m.get_str(&["gid"]).or(m.as_str())?.trim().parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam_client::appinfo::tests::info;

    #[test]
    fn a_closed_branch_joins_the_rest() {
        let section = parse(br#""depots" { "branches" { "secret" { "buildid" "12" "pwdrequired" "1" } } "11" { "manifests" { "secret" { "gid" "5" } } } "12" { "manifests" { "secret" "6" } } }"#).unwrap();
        assert_eq!(versions(&section, "secret"), [5, 6]);
        let mut i = info(10, r#""depots" { "branches" { "public" { "buildid" "3" } "secret" { "pwdrequired" "1" } } "11" { "config" { "oslist" "windows" } "manifests" { "public" "4" } } }"#);
        i.open(section);
        let d = i.depots();
        assert_eq!((d.len(), d[0].oslist.as_str(), d[0].versions["secret"].manifest, d[0].versions["public"].manifest), (2, "windows", 5, 4));
        assert_eq!((i.build_id("secret").as_deref(), i.branches().len()), (Some("12"), 2));
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Live, only reading: codes the authors of the games published themselves, and a wrong one.
    #[test]
    #[ignore]
    fn beta_codes_live() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            for (app, code) in [
                (896660, "yesimadebackups"),
                (896660, "certainly not a code"),
            ] {
                let got = c.check_beta_code(app, code).await;
                println!("{app}: {got:?}");
                for b in got.unwrap_or_default() {
                    set_opened_betas(vec![(app, b.clone())]);
                    let info = c.app_info(app).await.unwrap();
                    println!("  builds: public {:?}, {} {:?}", info.build_id("public"), b.branch, info.build_id(&b.branch));
                    for d in info.depots() {
                        let Some(v) = d.versions.get(&b.branch) else { continue };
                        let files = c.depot_files(app, d.id, v.manifest).await;
                        println!("  depot {}: {:?} files", d.id, files.map(|f| f.len()).map_err(|e| format!("{e:#}")));
                    }
                }
            }
        });
    }
}
