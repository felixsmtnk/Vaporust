//! Which depots of a game to download.

use super::appinfo::{AppInfo, Depot};
use super::*;
use crate::core::error::{ErrorKind, TypedError};
use steam_vent_proto::steammessages_clientserver_2::{CMsgClientGetDepotDecryptionKey, CMsgClientGetDepotDecryptionKeyResponse};

/// The depots of a game or of a DLC, in Steam's order: files of a later one win over an earlier one.
pub(super) struct Depots {
    app: u32,
    /// With the app through which Steam gives access to the depot.
    list: Vec<(Depot, u32)>,
}

/// A depot to download.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Pick {
    /// The app through which Steam gives access.
    pub app: u32,
    pub depot: u32,
    pub manifest: u64,
    /// Bytes on the disk, 0 - unknown.
    pub size: u64,
    /// The game does not work without it.
    pub required: bool,
    /// This very version was asked for.
    pub pinned: bool,
    /// The DLC it belongs to.
    pub dlc: Option<u32>,
}

/// Who can tell what depots an app has. (A closure will not do: its futures are not `Send` in general.)
pub(super) trait Owners {
    fn depots_of(&self, app: u32) -> impl Future<Output = Result<Vec<Depot>>> + Send;
}

impl Owners for SteamClient {
    async fn depots_of(&self, app: u32) -> Result<Vec<Depot>> {
        Ok(self.app_info(app).await?.depots())
    }
}

impl Depots {
    /// Of a game or of a DLC by itself. A depot that another app owns is looked up there: `owners` knows
    /// that app. With `only`, just these depots matter, and they may be out of date.
    pub(super) async fn resolve(
        app: u32,
        own: Vec<Depot>,
        only: Option<&HashMap<u64, u64>>,
        owners: &impl Owners,
    ) -> Result<Self> {
        let mut asked: HashMap<u32, Vec<Depot>> = HashMap::new();
        let mut list = Vec::new();
        for depot in own.into_iter().filter(|d| !d.apart) {
            if only.is_some_and(|only| !only.contains_key(&u64::from(depot.id))) {
                continue;
            }
            let (id, optional) = (depot.id, dlc_of(&depot, app).is_some());
            let whole = async {
                let (mut depot, mut source, mut seen) = (depot, app, vec![app]);
                let (mut link, mut known) = (depot.from_app, !depot.versions.is_empty());
                while let Some(owner) = link {
                    source = owner;
                    if known {
                        break;
                    }
                    if owner == 0 || seen.contains(&owner) || seen.len() > 16 {
                        bail!("depot {id} of app {app} leads nowhere");
                    }
                    seen.push(owner);
                    if let std::collections::hash_map::Entry::Vacant(e) = asked.entry(owner) {
                        let theirs = owners.depots_of(owner).await.with_context(|| format!("no information on app {owner}, which shares depot {id}"))?;
                        e.insert(theirs);
                    }
                    let theirs = asked[&owner].iter().find(|d| d.id == id).with_context(|| format!("app {owner} does not share depot {id}"))?;
                    link = theirs.from_app;
                    known = !theirs.versions.is_empty();
                    depot.inherit(theirs);
                }
                if source != app && !known && only.is_none() {
                    bail!("shared depot {id} of app {source} has no version");
                }
                Ok((depot, source))
            };
            match whole.await {
                Ok(found) => list.push(found),
                Err(e) if optional && only.is_none() => tracing::warn!("a DLC depot is left out: {e:#}"),
                Err(e) => return Err(e),
            }
        }
        Ok(Self { app, list })
    }

    /// Add the depots of `other` that are not here.
    pub(super) fn extend(&mut self, other: Depots) {
        for (depot, source) in other.list {
            if !self.list.iter().any(|(d, _)| d.id == depot.id) {
                self.list.push((depot, source));
            }
        }
    }

    fn dlc(&self, depot: &Depot) -> Option<u32> {
        dlc_of(depot, self.app)
    }

    /// Those Windows can use, without the 32-bit ones that have a 64-bit twin: both may have the
    /// same files with different contents.
    fn on_windows(&self) -> impl Iterator<Item = &(Depot, u32)> {
        let has_64 = |dlc| self.list.iter().any(|(d, _)| d.osarch == "64" && d.for_windows() && self.dlc(d) == dlc);
        self.list.iter().filter(move |(d, _)| d.for_windows() && !(d.osarch == "32" && has_64(self.dlc(d))))
    }

    /// The languages of the game that have depots of their own.
    fn own_languages(&self) -> Vec<&str> {
        let of_game = |d: &Depot| !d.language.is_empty() && d.for_windows() && self.dlc(d).is_none();
        let mut out: Vec<&str> = self.list.iter().filter(|(d, _)| of_game(d)).map(|(d, _)| d.language.as_str()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The languages an installation can choose from.
    pub(super) fn languages(&self) -> Vec<String> {
        let mut out: Vec<String> = self.own_languages().into_iter().map(str::to_string).collect();
        if !out.iter().any(|l| l == "english") {
            out.push("english".into());
            out.sort();
        }
        out
    }

    /// The language to write down as chosen: `wanted`, if the game has files for it. For a game with
    /// no language files nothing is written, and English only if it was chosen on purpose.
    pub(super) fn chosen_language(&self, wanted: &str, on_purpose: bool) -> Option<String> {
        let (wanted, own) = (wanted.trim().to_lowercase(), self.own_languages());
        (own.contains(&wanted.as_str()) || (on_purpose && !own.is_empty() && wanted == "english")).then_some(wanted)
    }

    fn pick(&self, depot: &Depot, source: u32, manifest: u64, branch: &str) -> Pick {
        Pick {
            app: source,
            depot: depot.id,
            manifest,
            size: depot.version(branch).and_then(|v| v.size).or(depot.max_size).unwrap_or(0),
            required: self.dlc(depot).is_none(),
            pinned: false,
            dlc: self.dlc(depot),
        }
    }

    /// What an installation downloads. Versions in `pins` win over everything; `filter` leaves only
    /// these depots; those in `installed` stay even if they are not for this computer.
    pub(super) fn for_install(
        &self,
        branch: &str,
        language: &str,
        filter: Option<&[u32]>,
        pins: &HashMap<u32, u64>,
        installed: &HashMap<u64, u64>,
    ) -> Vec<Pick> {
        let fitting: HashSet<u32> = self
            .on_windows()
            .map(|(d, _)| d)
            .filter(|d| !d.deck_only || installed.contains_key(&u64::from(d.id)))
            .filter(|d| d.language.is_empty() || d.language.eq_ignore_ascii_case(language))
            .filter(|d| filter.is_none_or(|only| only.contains(&d.id)))
            .map(|d| d.id)
            .collect();
        let pick = |(depot, source): &(Depot, u32)| match pins.get(&depot.id) {
            Some(&manifest) => Some(Pick { pinned: true, ..self.pick(depot, *source, manifest, branch) }),
            None if fitting.contains(&depot.id) => Some(self.pick(depot, *source, depot.manifest(branch)?, branch)),
            None => None,
        };
        self.list.iter().filter_map(pick).collect()
    }

    /// The installed depots in their current versions.
    pub(super) fn for_update(&self, installed: &HashMap<u64, u64>, branch: &str) -> Vec<Pick> {
        let here = self.list.iter().filter(|(d, _)| installed.contains_key(&u64::from(d.id)));
        here.filter_map(|(d, source)| Some(self.pick(d, *source, d.manifest(branch)?, branch))).collect()
    }

    /// The installed depots in their installed versions, also when Steam does not list them any more.
    pub(super) fn for_verify(&self, installed: &HashMap<u64, u64>) -> Vec<Pick> {
        let known = self.list.iter().filter_map(|(d, source)| Some(self.pick(d, *source, *installed.get(&u64::from(d.id))?, "public")));
        let unknown = installed
            .iter()
            .filter_map(|(&id, &manifest)| Some((u32::try_from(id).ok()?, manifest)))
            .filter(|(id, _)| !self.list.iter().any(|(d, _)| d.id == *id))
            .map(|(depot, manifest)| Pick { app: self.app, depot, manifest, required: true, ..Default::default() });
        unknown.chain(known).collect()
    }

    /// The current version of every depot that has one.
    pub(super) fn versions(&self, branch: &str) -> HashMap<u32, u64> {
        self.list.iter().filter_map(|(d, _)| Some((d.id, d.manifest(branch)?))).collect()
    }

    /// The app through which Steam gives access to a depot.
    pub(super) fn source(&self, depot: u32) -> u32 {
        self.list.iter().find(|(d, _)| d.id == depot).map_or(self.app, |(_, source)| *source)
    }
}

/// The DLC a depot of `app` belongs to.
fn dlc_of(depot: &Depot, app: u32) -> Option<u32> {
    Some(depot.dlc).filter(|&dlc| dlc != 0 && dlc != app)
}

/// Steam gave no key to a depot.
#[derive(Debug)]
pub(super) struct NoKey {
    pub depot: u32,
    pub result: i32,
}

impl std::fmt::Display for NoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Steam gave no key to depot {} (answer {})", self.depot, self.result)
    }
}

impl std::error::Error for NoKey {}

/// Whether a depot can be left out after such an error: the account has no right to it (Steam lists
/// depots of all editions of a game), or the game works without it. Never one asked for by version.
pub(super) fn may_skip(error: &anyhow::Error, pick: &Pick) -> bool {
    const ACCESS_DENIED: i32 = 15;
    !pick.pinned && error.downcast_ref::<NoKey>().is_some_and(|e| e.result == ACCESS_DENIED || !pick.required)
}

/// Leave out the picks with errors. Any that may not be left out is an error, and so is having
/// nothing of the game itself left.
pub(super) fn drop_failed(picks: &mut Vec<Pick>, errors: &HashMap<u32, anyhow::Error>) -> Result<()> {
    for pick in picks.iter() {
        if let Some(e) = errors.get(&pick.depot) {
            if !may_skip(e, pick) {
                bail!(TypedError::new(crate::core::error::classify(e).kind, format!("depot {}: {e:#}", pick.depot)));
            }
            tracing::warn!("depot {} is left out: {e:#}", pick.depot);
        }
    }
    let required = picks.iter().any(|p| p.required);
    picks.retain(|p| !errors.contains_key(&p.depot));
    if picks.is_empty() || (required && !picks.iter().any(|p| p.required)) {
        bail!(TypedError::new(ErrorKind::AccessDenied, "Steam gives this account no access to the files of the game"));
    }
    Ok(())
}

impl SteamClient {
    /// The depots of a game.
    pub(super) async fn game_depots(&self, app: u32, info: &AppInfo, only: Option<&HashMap<u64, u64>>) -> Result<Depots> {
        Depots::resolve(app, info.depots(), only, self).await
    }

    /// The depots a DLC adds to its game. Most are listed with the game; the rest with the DLC itself.
    /// Those the game has installed on its own account are left to the game.
    pub(super) async fn dlc_depots(&self, game: u32, dlc: u32, info: &AppInfo, of_game: &HashSet<u32>) -> Result<Depots> {
        let games = self.app_info(game).await?.depots();
        let own = info.depots().into_iter().filter(|d| !games.iter().any(|g| g.id == d.id && dlc_of(g, game).is_some())).collect();
        let tagged = games.into_iter().filter(|d| dlc_of(d, game) == Some(dlc)).collect();
        let mut all = Depots::resolve(game, tagged, None, self).await?;
        all.app = dlc;
        all.extend(Depots::resolve(dlc, own, None, self).await?);
        all.list.retain(|(d, _)| !of_game.contains(&d.id));
        Ok(all)
    }

    pub(super) async fn depot_key(&self, app: u32, depot: u32) -> Result<[u8; 32]> {
        let mut request = CMsgClientGetDepotDecryptionKey::new();
        request.set_depot_id(depot);
        request.set_app_id(app);
        let reply: CMsgClientGetDepotDecryptionKeyResponse = self.require_connection()?.job(request).await?;
        if reply.eresult() != 1 {
            return Err(NoKey { depot, result: reply.eresult() }.into());
        }
        reply.depot_encryption_key().try_into().map_err(|_| anyhow!("Steam sent a broken key to depot {depot}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::appinfo::tests::info;
    use super::*;

    struct Fake<F>(F);

    impl<F: Fn(u32) -> Result<Vec<Depot>>> Owners for Fake<F> {
        fn depots_of(&self, app: u32) -> impl Future<Output = Result<Vec<Depot>>> + Send {
            std::future::ready((self.0)(app))
        }
    }

    async fn depots(app: u32, text: &str) -> Depots {
        Depots::resolve(app, info(app, &format!("\"depots\" {{ {text} }}")).depots(), None, &Fake(|_| bail!("offline"))).await.unwrap()
    }

    fn ids(picks: &[Pick]) -> Vec<u32> {
        picks.iter().map(|p| p.depot).collect()
    }

    fn install(d: &Depots, language: &str) -> Vec<Pick> {
        d.for_install("public", language, None, &HashMap::new(), &HashMap::new())
    }

    const GAME: &str = r#"
        "11" { "manifests" { "public" { "gid" "1" "size" "10" } "beta" { "gid" "2" } } }
        "12" { "config" { "oslist" "linux" } "manifests" { "public" { "gid" "3" } } }
        "13" { "config" { "language" "German" } "maxsize" "7" "manifests" { "public" "4" } }
        "14" { "config" { "language" "english" } "manifests" { "public" "5" } }
        "15" { "config" { "steamdeck" "1" } "manifests" { "public" "6" } }
        "16" { "dlcappid" "20" "manifests" { "public" "7" } }
        "17" { "dlcappid" "20" "config" { "language" "polish" } "manifests" { "public" "8" } }
        "18" { "name" "nothing yet" }"#;

    #[tokio::test]
    async fn an_installation_takes_what_fits() {
        let d = depots(10, GAME).await;
        let picks = install(&d, "german");
        assert_eq!(ids(&picks), [11, 13, 16]);
        assert_eq!(picks.iter().map(|p| (p.manifest, p.size, p.required, p.dlc)).collect::<Vec<_>>(), [
            (1, 10, true, None),
            (4, 7, true, None),
            (7, 0, false, Some(20))
        ]);
        assert_eq!(ids(&install(&d, "english")), [11, 14, 16]);
        // One for the Steam Deck stays if it is there already.
        assert_eq!(ids(&d.for_install("public", "english", None, &HashMap::new(), &HashMap::from([(15, 1)]))), [11, 14, 15, 16]);
        assert_eq!(ids(&d.for_install("public", "english", Some(&[14, 12]), &HashMap::new(), &HashMap::new())), [14]);
    }

    #[tokio::test]
    async fn an_asked_version_wins() {
        let d = depots(10, GAME).await;
        let picks = d.for_install("public", "english", Some(&[11]), &HashMap::from([(12, 99), (18, 98)]), &HashMap::new());
        assert_eq!(picks.iter().map(|p| (p.depot, p.manifest, p.pinned)).collect::<Vec<_>>(), [(11, 1, false), (12, 99, true), (18, 98, true)]);
    }

    #[tokio::test]
    async fn updates_and_checks_touch_installed_depots_only() {
        let d = depots(10, GAME).await;
        let installed = HashMap::from([(11, 100), (13, 101), (999, 102)]);
        let versions = |picks: Vec<Pick>| picks.iter().map(|p| (p.depot, p.manifest)).collect::<Vec<_>>();
        assert_eq!(versions(d.for_update(&installed, "beta")), [(11, 2), (13, 4)]);
        assert_eq!(versions(d.for_verify(&installed)), [(999, 102), (11, 100), (13, 101)]);
    }

    #[tokio::test]
    async fn languages_of_the_game_not_of_its_dlc() {
        let d = depots(10, GAME).await;
        assert_eq!(d.languages(), ["english", "german"]);
        assert_eq!(d.chosen_language(" German", false).as_deref(), Some("german"));
        assert_eq!(d.chosen_language("polish", true), None);
        assert_eq!(d.chosen_language("english", false).as_deref(), Some("english"));
        let german = depots(10, r#""13" { "config" { "language" "german" } }"#).await;
        assert_eq!(german.languages(), ["english", "german"]);
        assert_eq!((german.chosen_language("english", false), german.chosen_language("english", true).as_deref()), (None, Some("english")));
        let plain = depots(10, r#""11" { }"#).await;
        assert_eq!((plain.languages(), plain.chosen_language("english", true)), (vec!["english".to_string()], None));
    }

    #[tokio::test]
    async fn a_64_bit_twin_replaces_the_32_bit_depot() {
        let row = |id: u32, arch: &str, more: &str| format!(r#""{id}" {{ "config" {{ "osarch" "{arch}" "oslist" "windows" }} {more} "manifests" {{ "public" "{id}" }} }}"#);
        let both = depots(1, &(row(1, "32", "") + &row(2, "64", ""))).await;
        assert_eq!(ids(&install(&both, "english")), [2]);
        let one = depots(1, &row(1, "32", "")).await;
        assert_eq!(ids(&install(&one, "english")), [1]);
        // The twin of a DLC says nothing about the game.
        let dlc = depots(1, &(row(1, "32", "") + &row(2, "64", r#""dlcappid" "5""#))).await;
        assert_eq!(ids(&install(&dlc, "english")), [1, 2]);
    }

    #[tokio::test]
    async fn shared_depots_are_found_where_they_live() {
        let own = info(10, r#""depots" { "100" { "depotfromapp" "20" "name" "Mine" } "101" { "depotfromapp" "20" "manifests" { "public" "5" } }
            "102" { "depotfromapp" "20" "sharedinstall" "1" } "103" { "depotfromapp" "20" } }"#);
        let asked = std::cell::RefCell::new(Vec::new());
        let d = Depots::resolve(10, own.depots(), None, &Fake(|app| {
            asked.borrow_mut().push(app);
            Ok(match app {
                20 => info(20, r#""depots" { "100" { "name" "Theirs" "maxsize" "9" "manifests" { "public" "7" } } "103" { "depotfromapp" "30" } }"#).depots(),
                _ => info(30, r#""depots" { "103" { "config" { "oslist" "windows" } "manifests" { "public" "8" } } }"#).depots(),
            })
        }))
        .await
        .unwrap();
        assert_eq!(asked.into_inner(), [20, 30]);
        let picks = install(&d, "english");
        assert_eq!(picks.iter().map(|p| (p.depot, p.app, p.manifest)).collect::<Vec<_>>(), [(100, 20, 7), (101, 20, 5), (103, 30, 8)]);
        assert_eq!((d.list[0].0.name.as_str(), d.source(103), d.source(1)), ("Mine", 30, 10));
    }

    #[tokio::test]
    async fn a_shared_depot_that_cannot_be_found() {
        let looped = &Fake(|app: u32| Ok(info(app, &format!(r#""depots" {{ "100" {{ "depotfromapp" "{}" }} }}"#, 50 - app)).depots()));
        let own = |more: &str| info(20, &format!(r#""depots" {{ "1" {{ "manifests" {{ "public" "1" }} }} "100" {{ "depotfromapp" "30" {more} }} }}"#)).depots();
        assert!(Depots::resolve(20, own(""), None, looped).await.is_err());
        // One of a DLC only goes missing.
        let d = Depots::resolve(20, own(r#""dlcappid" "5""#), None, looped).await.unwrap();
        assert_eq!(ids(&install(&d, "english")), [1]);
        // One that is not installed does not get in the way of an update.
        assert!(Depots::resolve(20, own(""), Some(&HashMap::from([(1, 1)])), looped).await.is_ok());
    }

    #[test]
    fn what_may_be_left_out() {
        let pick = |depot, required, pinned| Pick { depot, required, pinned, ..Default::default() };
        let refused = |depot, result| anyhow::Error::new(NoKey { depot, result }).context("asked");
        let after = |picks: &[Pick], errors: Vec<(u32, anyhow::Error)>| {
            let mut picks = picks.to_vec();
            drop_failed(&mut picks, &errors.into_iter().collect()).map(|()| ids(&picks))
        };
        let game = [pick(1, true, false), pick(2, true, false), pick(3, false, false), pick(4, false, true)];
        assert_eq!(after(&game, vec![]).unwrap(), [1, 2, 3, 4]);
        assert_eq!(after(&game, vec![(2, refused(2, 15)), (3, refused(3, 2))]).unwrap(), [1, 4]);
        // Another refusal of a needed one, a refusal of an asked version, a broken connection.
        assert!(after(&game, vec![(2, refused(2, 2))]).is_err());
        assert!(after(&game, vec![(4, refused(4, 15))]).is_err());
        assert!(after(&game, vec![(3, anyhow!("timed out"))]).is_err());
        // Nothing of the game itself is left.
        let e = after(&game, vec![(1, refused(1, 15)), (2, refused(2, 15))]).unwrap_err();
        assert_eq!(crate::core::error::classify(&e).kind, ErrorKind::AccessDenied);
    }
}
