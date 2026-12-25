//! What the account has, by the list of licences Steam sends after the login.

use super::*;
use crate::core::kv::parse;
use std::pin::Pin;
use std::sync::{LazyLock, Mutex};
use steam_vent::connection::{ReadonlyConnection, UnAuthenticatedConnection};
use steam_vent_proto::steammessages_clientserver::CMsgClientLicenseList;
use tokio_stream::{Stream, StreamExt};

/// ELicenseFlags of a licence that gives nothing: pending, expired, cancelled and the like.
const INACTIVE: u32 = 0x04 | 0x08 | 0x10 | 0x20 | 0x400 | 0x800 | 0x2000 | 0x10000;
/// Lent by someone of the family.
const BORROWED: u32 = 0x4000;

/// How long to wait for the list after the login.
const LIST_WAIT: Duration = Duration::from_secs(5);

/// The package and its token; whose it is, if it is borrowed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Licence {
    package: u32,
    token: u64,
    lender: Option<u32>,
    /// When the account got it.
    since: u32,
}

/// The apps the account has, its own and borrowed ones.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct OwnedApps {
    own: HashSet<u32>,
    since: HashMap<u32, u32>,
    borrowed: HashMap<u32, HashSet<u32>>,
}

impl OwnedApps {
    fn new(licences: &[Licence], packages: &HashMap<u32, Vec<u32>>) -> Self {
        let mut all = Self::default();
        for licence in licences {
            let apps = packages.get(&licence.package).into_iter().flatten();
            match licence.lender {
                None => {
                    for &app in apps {
                        all.own.insert(app);
                        let first = all.since.entry(app).or_insert(licence.since);
                        *first = licence.since.min(*first);
                    }
                }
                Some(lender) => all.borrowed.entry(lender).or_default().extend(apps),
            }
        }
        all
    }

    /// Whether a DLC works with the game. A borrowed one does only with the game of the same lender.
    pub(super) fn owns_dlc(&self, game: u32, dlc: u32) -> bool {
        let together = || self.borrowed.values().any(|apps| apps.contains(&game) && apps.contains(&dlc));
        self.own.contains(&dlc) || (!self.own.contains(&game) && together())
    }
}

/// The licences of an account, and their apps once somebody asked.
#[derive(Default)]
struct Known {
    licences: Arc<Vec<Licence>>,
    apps: Option<Arc<OwnedApps>>,
}

/// By SteamID.
static KNOWN: LazyLock<Mutex<HashMap<u64, Known>>> = LazyLock::new(Default::default);
static ARRIVED: LazyLock<tokio::sync::Notify> = LazyLock::new(Default::default);

fn known() -> std::sync::MutexGuard<'static, HashMap<u64, Known>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn active(list: &CMsgClientLicenseList) -> Vec<Licence> {
    let licences = list.licenses.iter().filter(|l| l.flags() & INACTIVE == 0);
    licences
        .map(|l| Licence { package: l.package_id(), token: l.access_token(), lender: (l.flags() & BORROWED != 0).then(|| l.owner_id()), since: l.time_created() })
        .collect()
}

type Lists = Pin<Box<dyn Stream<Item = std::result::Result<CMsgClientLicenseList, steam_vent::NetworkError>> + Send>>;

/// Before the login: the list comes at once after it.
pub(super) fn subscribe(connection: &UnAuthenticatedConnection) -> Lists {
    Box::pin(connection.on::<CMsgClientLicenseList>())
}

/// Remember every list until the connection ends.
pub(super) fn watch(mut lists: Lists, steam_id: u64) {
    tokio::spawn(async move {
        while let Some(list) = lists.next().await {
            if let Ok(list) = list
                && list.eresult() == 1
            {
                known().insert(steam_id, Known { licences: Arc::new(active(&list)), apps: None });
                ARRIVED.notify_waiters();
            }
        }
    });
}

async fn licences_of(steam_id: u64) -> Option<Arc<Vec<Licence>>> {
    let end = tokio::time::Instant::now() + LIST_WAIT;
    loop {
        // Listen first, look then: the list may come in between.
        let mut arrived = std::pin::pin!(ARRIVED.notified());
        arrived.as_mut().enable();
        if let Some(k) = known().get(&steam_id) {
            return Some(k.licences.clone());
        }
        tokio::time::timeout_at(end, arrived).await.ok()?;
    }
}

/// None if Steam sent no list.
pub(super) async fn owned_apps(connection: &Connection) -> Result<Option<Arc<OwnedApps>>> {
    let me = u64::from(connection.steam_id());
    let Some(licences) = licences_of(me).await else { return Ok(None) };
    if let Some(apps) = known().get(&me).and_then(|k| k.apps.clone()) {
        return Ok(Some(apps));
    }
    let wanted = licences.iter().map(|l| (l.package, l.token)).collect();
    let mut packages = HashMap::new();
    appinfo::packages(connection, &wanted, |id, content| {
        packages.insert(id, apps_in(content));
    })
    .await?;
    let apps = Arc::new(OwnedApps::new(&licences, &packages));
    // Not if another list came in the meantime.
    if let Some(k) = known().get_mut(&me).filter(|k| Arc::ptr_eq(&k.licences, &licences)) {
        k.apps = Some(apps.clone());
    }
    Ok(Some(apps))
}

impl SteamClient {
    /// When each own app came to the account (the first of its packages).
    pub async fn owned_since(&self) -> Result<HashMap<u32, u32>> {
        let apps = owned_apps(self.require_connection()?).await?.context("Steam sent no list of licences")?;
        Ok(apps.since.clone())
    }
}

/// The apps a package gives.
fn apps_in(package: &[u8]) -> Vec<u32> {
    // Four bytes with the number of the package stand before the binary form.
    let binary = package.get(4..).and_then(|rest| parse(rest).ok());
    let Some(tree) = binary.or_else(|| parse(package).ok()) else { return Vec::new() };
    let root = tree.value();
    let inside = || root.as_obj().and_then(|o| o.values().find_map(|v| v.get("appids")));
    let list = root.get("appids").or_else(inside).and_then(|v| v.as_obj());
    let number = |v: &steam_vdf_parser::Value| v.as_i32().and_then(|n| u32::try_from(n).ok()).or_else(|| v.as_str()?.trim().parse().ok());
    list.into_iter().flat_map(|apps| apps.values().filter_map(number)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_vent_proto::steammessages_clientserver::cmsg_client_license_list::License;

    fn licence(package: u32, flags: u32, owner: u32) -> License {
        let mut l = License::new();
        l.set_package_id(package);
        l.set_flags(flags);
        l.set_owner_id(owner);
        l.set_access_token(u64::from(package) * 7);
        l
    }

    #[test]
    fn expired_and_pending_licences_give_nothing() {
        let mut list = CMsgClientLicenseList::new();
        list.licenses = vec![licence(1, 0, 9), licence(2, 0x08, 9), licence(3, 0x04, 9), licence(4, 0x01, 9), licence(5, 0x4200, 8)];
        let got: Vec<_> = active(&list).iter().map(|l| (l.package, l.token, l.lender)).collect();
        assert_eq!(got, [(1, 7, None), (4, 28, None), (5, 35, Some(8))]);
    }

    #[test]
    fn a_borrowed_dlc_needs_the_game_of_its_lender() {
        let l = |package, lender| Licence { package, token: 0, lender, since: package };
        let packages = HashMap::from([(1, vec![10]), (2, vec![10, 11]), (3, vec![11]), (4, vec![10])]);
        let has = |licences: &[Licence]| OwnedApps::new(licences, &packages).owns_dlc(10, 11);
        assert!(has(&[l(1, None), l(3, None)]) && has(&[l(3, None)]));
        assert!(!has(&[l(1, None), l(2, Some(7))]), "the own game does not take a lent DLC");
        assert!(has(&[l(2, Some(7))]));
        let own = OwnedApps::new(&[l(4, None), l(1, None), l(2, Some(7))], &packages);
        assert_eq!(own.since, HashMap::from([(10, 1)]), "the first own package");
        assert!(!has(&[l(4, Some(7)), l(3, Some(8))]));
    }

    #[test]
    fn packages_are_read_in_both_forms() {
        assert_eq!(apps_in(br#""1749304" { "packageid" "1749304" "appids" { "0" "5045500" "1" "5045501" } }"#).len(), 2);
        // Vampire Survivors: Legacy of the Moonspell; ELDEN RING.
        assert_eq!(apps_in(include_bytes!("tests/fixtures/package-799655.bin")), [2230760]);
        assert!(apps_in(include_bytes!("tests/fixtures/package-660700.bin")).contains(&1245620));
        assert!(apps_in(b"\x01\x02garbage").is_empty() && apps_in(b"").is_empty());
    }
}
