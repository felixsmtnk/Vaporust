mod cookies;

#[test]
fn cookies_go_only_to_steam() {
    for u in [
        "https://steamcommunity.com/groups/x",
        "https://store.steampowered.com/app/70",
        "https://help.steampowered.com/en/",
    ] {
        assert!(super::steam_only(u).is_ok(), "{u}");
    }
    for u in [
        "http://steamcommunity.com/groups/x",
        "https://steamcommunity.com.evil.com/",
        "https://evil.com/?steamcommunity.com",
        "https://steamcommunity.com@evil.com/",
        "https://evilsteampowered.com/",
        "https://steamcommunity.com:8443/",
        "file:///c:/x",
        "",
    ] {
        assert!(super::steam_only(u).is_err(), "{u}");
    }
}
