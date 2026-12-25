//! What a child of the family may do: the games, the parts of Steam, the hours. An adult of the
//! family changes it without a PIN. The settings also hold the hash of the PIN and the address
//! for its recovery: those go back to Steam as they came and never leave this module.

use super::*;
use steam_vent_proto::steammessages_parental_objects::{
    ParentalApp, ParentalPlaytimeDay, ParentalPlaytimeRestrictions, ParentalSettings, ParentalTemporaryPlaytimeRestrictions,
};
use steam_vent_proto::steammessages_parental_steamclient::{
    CParental_ApproveFeatureAccess_Request, CParental_ApprovePlaytime_Request, CParental_DisableParentalSettings_Request,
    CParental_EnableParentalSettings_Request, CParental_GetParentalSettings_Request, CParental_GetRequests_Request,
    CParental_SetParentalSettings_Request,
};

/// Bits of the parts of Steam (EParentalFeature); the settings page offers these four.
const STORE: u32 = 1 << 1;
const COMMUNITY: u32 = 1 << 2;
const PROFILE: u32 = 1 << 3;
const FRIENDS: u32 = 1 << 4;

/// 48 half-hours of a day.
pub const WHOLE_DAY: u64 = 0xFFFF_FFFF_FFFF;
const MINUTES: u32 = 24 * 60;

/// A day of the week: when playing is allowed (a bit for every half-hour) and for how many minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayDay {
    pub hours: u64,
    pub minutes: u32,
}

impl Default for PlayDay {
    fn default() -> Self {
        Self { hours: WHOLE_DAY, minutes: MINUTES }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParentalRules {
    pub enabled: bool,
    /// Every game, or only those of `games`.
    pub all_games: bool,
    pub games: std::collections::BTreeSet<u32>,
    pub store: bool,
    pub community: bool,
    pub profile: bool,
    pub friends: bool,
    pub limit_time: bool,
    /// From Sunday.
    pub days: [PlayDay; 7],
}

/// What a child asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentalAsk {
    pub id: u64,
    pub child: u64,
    pub time: u32,
    /// The bits of the parts of Steam; 0 - more time to play.
    pub features: u32,
}

impl ParentalAsk {
    /// (store, community, profile, friends)
    pub fn parts(&self) -> (bool, bool, bool, bool) {
        let has = |bit| self.features & bit != 0;
        (has(STORE), has(COMMUNITY), has(PROFILE), has(FRIENDS))
    }
}

fn read(s: &ParentalSettings) -> ParentalRules {
    let has = |bit| s.enabled_features() & bit != 0;
    // The own list of the account wins over the base one.
    let mut games = std::collections::BTreeSet::new();
    for a in s.applist_base.iter().chain(&s.applist_custom) {
        if a.is_allowed() {
            games.insert(a.appid());
        } else {
            games.remove(&a.appid());
        }
    }
    let mut days = [PlayDay::default(); 7];
    if let Some(p) = s.playtime_restrictions.as_ref() {
        for (day, from) in days.iter_mut().zip(&p.playtime_days) {
            *day = PlayDay { hours: from.allowed_time_windows() & WHOLE_DAY, minutes: from.allowed_daily_minutes().min(MINUTES) };
        }
    }
    ParentalRules {
        enabled: s.is_enabled(),
        all_games: s.applist_base_id() == 0,
        games,
        store: has(STORE),
        community: has(COMMUNITY),
        profile: has(PROFILE),
        friends: has(FRIENDS),
        limit_time: s.playtime_restrictions.as_ref().is_some_and(|p| p.apply_playtime_restrictions()),
        days,
    }
}

/// Changes only what `ParentalRules` knows about.
fn write(s: &mut ParentalSettings, r: &ParentalRules) {
    s.set_is_enabled(r.enabled);
    s.set_applist_base_id(if r.all_games { 0 } else { 1 });
    let app = |id: u32, allowed| {
        let mut a = ParentalApp::new();
        a.set_appid(id);
        a.set_is_allowed(allowed);
        a
    };
    // A game the base list allows has to be named to be forbidden.
    let forbidden: Vec<u32> = s.applist_base.iter().filter(|a| a.is_allowed() && !r.games.contains(&a.appid())).map(|a| a.appid()).collect();
    s.applist_custom = r.games.iter().map(|id| app(*id, true)).chain(forbidden.into_iter().map(|id| app(id, false))).collect();
    let mut bits = s.enabled_features();
    for (bit, on) in [(STORE, r.store), (COMMUNITY, r.community), (PROFILE, r.profile), (FRIENDS, r.friends)] {
        bits = if on { bits | bit } else { bits & !bit };
    }
    s.set_enabled_features(bits);
    let mut p = ParentalPlaytimeRestrictions::new();
    p.set_apply_playtime_restrictions(r.limit_time);
    p.playtime_days = r.days.iter().map(day).collect();
    s.playtime_restrictions = Some(p).into();
}

fn day(d: &PlayDay) -> ParentalPlaytimeDay {
    let mut to = ParentalPlaytimeDay::new();
    to.set_allowed_time_windows(d.hours & WHOLE_DAY);
    to.set_allowed_daily_minutes(d.minutes.min(MINUTES));
    to
}

impl SteamClient {
    async fn parental_settings(&self, steam_id: u64) -> Result<ParentalSettings> {
        let mut request = CParental_GetParentalSettings_Request::new();
        request.set_steamid(steam_id);
        let mut answer = self.require_connection()?.service_method(request).await.context("Steam did not tell about the restrictions")?;
        Ok(answer.settings.take().unwrap_or_default())
    }

    /// The restrictions of this account or of a child of the family.
    pub async fn parental_rules(&self, steam_id: u64) -> Result<ParentalRules> {
        Ok(read(&self.parental_settings(steam_id).await?))
    }

    /// An adult of the family changes the restrictions of a child.
    pub async fn set_parental_rules(&self, child: u64, rules: &ParentalRules) -> Result<()> {
        let connection = self.require_connection()?;
        let mut settings = self.parental_settings(child).await?;
        let was = settings.is_enabled();
        write(&mut settings, rules);
        if !rules.enabled {
            if !was {
                return Ok(());
            }
            let mut request = CParental_DisableParentalSettings_Request::new();
            request.set_steamid(child);
            connection.service_method(request).await.context("Steam did not switch the restrictions off")?;
        } else if was {
            let mut request = CParental_SetParentalSettings_Request::new();
            request.set_steamid(child);
            request.settings = Some(settings).into();
            connection.service_method(request).await.context("Steam did not save the restrictions")?;
        } else {
            let mut request = CParental_EnableParentalSettings_Request::new();
            request.set_steamid(child);
            request.settings = Some(settings).into();
            connection.service_method(request).await.context("Steam did not switch the restrictions on")?;
        }
        Ok(())
    }

    /// What the children of the family wait for.
    pub async fn parental_asks(&self, family: u64) -> Result<Vec<ParentalAsk>> {
        let mut request = CParental_GetRequests_Request::new();
        request.set_family_groupid(family);
        let answer = self.require_connection()?.service_method(request).await.context("Steam did not list the requests of the children")?;
        let parts = answer.feature_requests.iter().filter(|r| r.time_responded() == 0).map(|r| ParentalAsk {
            id: r.requestid(),
            child: r.steamid(),
            time: r.time_requested(),
            features: r.features(),
        });
        let time = answer.playtime_requests.iter().filter(|r| r.time_responded() == 0).map(|r| ParentalAsk {
            id: r.requestid(),
            child: r.steamid(),
            time: r.time_requested(),
            features: 0,
        });
        let mut all: Vec<_> = parts.chain(time).collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.time));
        Ok(all)
    }

    /// `seconds` - for how long it is allowed; None - refused.
    pub async fn answer_parental_ask(&self, ask: &ParentalAsk, seconds: Option<u32>) -> Result<()> {
        let connection = self.require_connection()?;
        if ask.features != 0 {
            let mut request = CParental_ApproveFeatureAccess_Request::new();
            request.set_requestid(ask.id);
            request.set_steamid(ask.child);
            request.set_features(ask.features);
            request.set_approve(seconds.is_some());
            request.set_duration(seconds.unwrap_or(0));
            connection.service_method(request).await.context("Steam did not take the answer")?;
            return Ok(());
        }
        let mut request = CParental_ApprovePlaytime_Request::new();
        request.set_requestid(ask.id);
        request.set_steamid(ask.child);
        request.set_approve(seconds.is_some());
        if let Some(seconds) = seconds {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
            let mut free = ParentalTemporaryPlaytimeRestrictions::new();
            free.restrictions = Some(day(&PlayDay::default())).into();
            free.set_rtime_expires(now.saturating_add(seconds));
            request.restrictions_approved = Some(free).into();
        }
        connection.service_method(request).await.context("Steam did not take the answer")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: u32, allowed: bool) -> ParentalApp {
        let mut a = ParentalApp::new();
        a.set_appid(id);
        a.set_is_allowed(allowed);
        a
    }

    #[test]
    fn unknown_parts_are_kept() {
        let mut s = ParentalSettings::new();
        s.set_enabled_features(STORE | 1 << 11);
        s.set_passwordhash(vec![1, 2, 3]);
        s.set_applist_base_id(1);
        s.applist_base = vec![app(70, true), app(10, true)];
        s.applist_custom = vec![app(10, false), app(620, true)];
        let mut r = read(&s);
        assert!(r.store && !r.friends && !r.all_games && !r.limit_time);
        assert_eq!(r.games.iter().copied().collect::<Vec<_>>(), [70, 620]);
        assert_eq!(r.days, [PlayDay::default(); 7]);
        r.store = false;
        r.friends = true;
        r.games.remove(&70);
        r.limit_time = true;
        r.days[1] = PlayDay { hours: 0b1111, minutes: 90 };
        write(&mut s, &r);
        assert_eq!(s.enabled_features(), FRIENDS | 1 << 11);
        assert_eq!(s.passwordhash(), [1, 2, 3]);
        assert_eq!(read(&s), r);
    }

    #[test]
    fn a_request_names_its_parts() {
        let ask = ParentalAsk { id: 1, child: 2, time: 3, features: STORE | FRIENDS };
        assert_eq!(ask.parts(), (true, false, false, true));
    }
}
