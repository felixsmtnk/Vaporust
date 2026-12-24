//! Smaller Steam actions (reviews, awards, cart, curators, group chats, Workshop votes).

use crate::util::Shared as _;
use super::*;

/// Reread the latest conversation messages (after sending an image).
/// Second-tier commands (profile, chat, community, store, family, Workshop).
pub(crate) async fn second_plan(client: &SteamClient, cmd: Cmd, st: &Shared, ctx: &egui::Context) {
    use crate::actions as a;
    let msg = |r: Result<(), String>, ok: &str| match r {
        Ok(()) => ok.to_string(),
        Err(e) => trf!("Не получилось: {e}", "Failed: {e}"),
    };
    let (store, inv) = {
        let s = st.locked();
        (s.store.clone(), s.inv.clone())
    };
    let mut country = store.locked().country.clone();
    // The cart is paid from the account, so its prices are in the wallet's region, whatever region
    // was chosen for the store pages.
    if matches!(cmd, Cmd::CartLoad | Cmd::CartAdd { .. } | Cmd::CartAddAll(_) | Cmd::CartRemove(_) | Cmd::CartFor { .. }) {
        let known = inv.locked().wallet.as_ref().and_then(|w| w.as_ref().ok()).map(|w| w.country.to_uppercase());
        let wallet = match known.filter(|c| !c.is_empty()) {
            Some(c) => c,
            None => crate::store::wallet_country(client).await,
        };
        if !wallet.is_empty() {
            country = wallet;
        }
    }
    if country.is_empty() {
        country = client.ip_country().unwrap_or_default().to_string();
    }
    match cmd {
        Cmd::ProfileEditLoad => {
            let r = crate::profileedit::load(client).await;
            upd(st, ctx, |s| s.profile_edit = Some(r));
        }
        Cmd::ProfileEditSave(e) => {
            let r = crate::profileedit::save(client, &e).await;
            let fresh = crate::profileedit::load(client).await;
            upd(st, ctx, |s| {
                s.profile_edit_ok = r.is_ok();
                s.profile_edit_msg = Some(msg(r, tr!("Профиль сохранен.", "Profile saved.")));
                s.profile_edit = Some(fresh);
            });
        }
        Cmd::PrivacySave(p) => {
            let r = crate::profileedit::save_privacy(client, &p).await;
            let fresh = crate::profileedit::load(client).await;
            upd(st, ctx, |s| {
                s.profile_edit_ok = r.is_ok();
                s.profile_edit_msg = Some(msg(r, tr!("Настройки приватности сохранены.", "Privacy settings saved.")));
                s.profile_edit = Some(fresh);
            });
        }
        Cmd::AvatarUpload(p) => {
            upd(st, ctx, |s| s.profile_edit_msg = Some(tr!("Загружаю аватар...", "Uploading the avatar...").into()));
            let r = crate::profileedit::upload_avatar(client, &p).await;
            let fresh = crate::profileedit::load(client).await;
            upd(st, ctx, |s| {
                s.profile_edit_ok = r.is_ok();
                s.profile_edit_msg = Some(msg(r, tr!("Аватар обновлен (в списках друзей появится не сразу).", "Avatar updated (friend lists show it with a delay).")));
                s.profile_edit = Some(fresh);
            });
        }
        Cmd::SetNickname(friend, nick) => {
            let r = crate::profileedit::set_nickname(client, friend, &nick).await;
            upd(st, ctx, |s| {
                if r.is_ok() {
                    if let Some(f) = s.roster.writing().get_mut(&friend) {
                        f.nickname = if nick.trim().is_empty() { None } else { Some(nick.trim().to_string()) };
                    }
                }
                s.friend_msg = Some(msg(r, if nick.trim().is_empty() { tr!("Ник убран.", "Nickname removed.") } else { tr!("Ник сохранен.", "Nickname saved.") }));
            });
        }
        Cmd::ChatReaction { friend, time, ordinal, kind, name, add } => {
            let r = a::chat_reaction(client, friend, time, ordinal, kind, &name, add).await;
            if let Err(e) = r {
                upd(st, ctx, |s| Arc::make_mut(&mut s.chats).entry(friend).or_default().error = Some(trf!("Реакция не поставлена: {e}", "Reaction not added: {e}")));
            }
            reload_history(client, friend, st, ctx).await;
        }
        Cmd::CreateChatGroup { name, invitees } => {
            let r = a::create_chat_group(client, &name, &invitees).await;
            let groups = client.my_chat_groups().await;
            upd(st, ctx, |s| {
                s.action_msg = Some(match r {
                    Ok(_) => trf!("Групповой чат «{name}» создан, приглашения отправлены.", "Group chat \"{name}\" created, invitations sent."),
                    Err(e) => trf!("Не получилось: {e}", "Failed: {e}"),
                });
                if let Ok(g) = groups {
                    s.chat_groups = Some(Ok(g));
                }
            });
        }

        Cmd::ReviewLoad(appid) => {
            let r = a::review_load(client, appid).await;
            upd(st, ctx, |s| {
                s.my_reviews.insert(appid, r);
            });
        }
        Cmd::ReviewSave { appid, review } => {
            let r = a::review_save(client, appid, &review).await;
            let fresh = a::review_load(client, appid).await;
            upd(st, ctx, |s| {
                s.action_msg = Some(msg(r, tr!("Обзор опубликован.", "Review published.")));
                s.my_reviews.insert(appid, fresh);
            });
        }
        Cmd::CreateTopic { forum, title, text } => {
            let r = a::create_topic(client, &forum, &title, &text).await;
            upd(st, ctx, |s| {
                s.action_msg = Some(match r {
                    Ok(url) => trf!("Тема создана: {url}", "Topic created: {url}"),
                    Err(e) => trf!("Не получилось: {e}", "Failed: {e}"),
                });
            });
        }
        Cmd::AwardConfig => {
            let r = a::award_config(client).await;
            upd(st, ctx, |s| s.award_config = Some(r));
        }
        Cmd::Award { target_type, target, reaction } => {
            let r = a::award(client, target_type, &target, reaction).await;
            upd(st, ctx, |s| s.action_msg = Some(msg(r, tr!("Награда отправлена.", "Award sent."))));
        }
        Cmd::WishlistReorder(items) => {
            let r = a::wishlist_reorder(client, &items).await;
            upd(st, ctx, |s| s.action_msg = Some(msg(r, tr!("Порядок желаемого сохранен.", "Wishlist order saved."))));
        }
        Cmd::CartLoad => {
            let r = a::cart_get(client, &country).await;
            upd(st, ctx, |s| s.cart = Some(r));
        }
        Cmd::CartAdd { pkg: packageid, gift_to, bundle } => {
            let r = a::cart_add(client, packageid, &country, gift_to, bundle).await;
            let cart = a::cart_get(client, &country).await;
            upd(st, ctx, |s| {
                match r {
                    Ok(line) => s.cart_added = Some(line),
                    Err(e) => s.action_msg = Some(trf!("Не получилось: {e}", "Failed: {e}")),
                }
                s.cart = Some(cart);
            });
        }
        Cmd::CartAddAll(pkgs) => {
            let r = a::cart_add_all(client, &pkgs, &country).await;
            let cart = a::cart_get(client, &country).await;
            upd(st, ctx, |s| {
                s.action_msg = Some(match r {
                    Ok(()) => trf!("В корзине дополнений: {}", "DLC added to the cart: {}", pkgs.len()),
                    Err(e) => trf!("Не получилось: {e}", "Failed: {e}"),
                });
                s.cart = Some(cart);
            });
        }
        Cmd::CartRemove(lines) => {
            let mut failed = None;
            for line in lines {
                if let Err(e) = a::cart_remove(client, line, &country).await {
                    failed = Some(trf!("Не получилось: {e}", "Failed: {e}"));
                }
            }
            let cart = a::cart_get(client, &country).await;
            upd(st, ctx, |s| {
                s.action_msg = failed;
                s.cart = Some(cart);
            });
        }
        Cmd::CartFor { line, private, gift } => {
            let r = a::cart_for(client, line, &country, private, gift).await;
            let cart = a::cart_get(client, &country).await;
            upd(st, ctx, |s| {
                s.action_msg = r.err().map(|e| trf!("Не получилось: {e}", "Failed: {e}"));
                s.cart = Some(cart);
            });
        }
        Cmd::AppPackages(appid) => {
            let r = a::app_packages(appid, &country).await;
            upd(st, ctx, |s| {
                s.app_packages.insert(appid, r);
            });
        }
        Cmd::Curators(appid) => {
            let r = a::curators_for_app(appid).await;
            let store = st.locked().store.clone();
            store.locked().curators.insert(appid, r);
            ctx.request_repaint();
        }
        Cmd::FamilyInvite { family, steamid, role } => {
            let r = a::family_invite(client, &family, steamid, role).await;
            let me = client.steam_id().unwrap_or(0);
            let fresh = crate::family::load(client, me).await;
            upd(st, ctx, |s| {
                s.action_msg = Some(msg(r, tr!("Приглашение в семью отправлено (Steam попросит подтвердить по почте).", "Family invitation sent (Steam asks to confirm by email).")));
                s.family_group = Some(fresh);
            });
        }
        Cmd::AddFree(id, name, install) => {
            // A promotion ("free for a day") goes by the package, a free-to-play game by its number.
            let r = match client.request_free_license(id).await {
                Ok(true) => Ok(()),
                // Nothing new given: the free game is already in the account.
                Ok(false) if install => Ok(()),
                Ok(false) => a::add_free_package(client, id, &country).await,
                Err(e) => Err(format!("{e:#}")),
            };
            upd(st, ctx, |s| {
                if r.is_ok() {
                    s.free_added = Some((id, name.clone(), install));
                }
                s.action_msg = Some(match &r {
                    Ok(()) => trf!("«{name}» теперь в вашей библиотеке.", "\"{name}\" is now in your library."),
                    Err(e) => trf!("«{name}» не добавлена: {e}", "\"{name}\" was not added: {e}"),
                });
            });
        }
        Cmd::ShowcasesLoad => {
            let r = crate::showcases::load(client).await;
            upd(st, ctx, |s| s.showcases = Some(r));
        }
        Cmd::ShowcasesSave(f) => {
            let r = crate::showcases::save(client, &f).await;
            let fresh = crate::showcases::load(client).await;
            upd(st, ctx, |s| {
                s.profile_edit_ok = r.is_ok();
                s.profile_edit_msg = Some(msg(r, tr!("Витрины сохранены.", "Showcases saved.")));
                s.showcases = Some(fresh);
            });
        }
        Cmd::LookLoad => {
            let r = crate::profilelook::load(client).await;
            upd(st, ctx, |s| s.profile_look = Some(r));
        }
        Cmd::LookSet(what) => {
            let mut r = Ok(());
            for w in &what {
                r = crate::profilelook::set(client, w).await;
                if r.is_err() {
                    break;
                }
            }
            let fresh = crate::profilelook::load(client).await;
            upd(st, ctx, |s| {
                s.profile_edit_ok = r.is_ok();
                s.profile_edit_msg = Some(msg(r, tr!("Оформление профиля изменено.", "The look of the profile is changed.")));
                s.profile_look = Some(fresh);
            });
            // The profile page shows the new look right away.
            if let Some(me) = client.steam_id() {
                let x = crate::profile_extra::load(client, me).await;
                upd(st, ctx, |s| {
                    if let Ok(x) = x {
                        s.profile_extra.insert(me, Ok(x));
                    }
                });
            }
        }
        Cmd::FamilyCreate(name) => {
            let r = match client.steam_id() {
                Some(me) => a::family_create(client, &name, me).await,
                None => Err(tr!("нет входа", "not logged in").into()),
            };
            let fam = match (&r, client.steam_id()) {
                (Ok(()), Some(me)) => Some(crate::family::load(client, me).await),
                _ => None,
            };
            upd(st, ctx, |s| {
                s.action_msg = r.err().map(|e| trf!("Семья не создана: {e}", "The family was not created: {e}"));
                if let Some(f) = fam {
                    s.family_group = Some(f);
                }
            });
        }
        Cmd::FamilyCancel { family, steamid } => {
            let r = a::family_cancel(client, &family, steamid).await;
            let me = client.steam_id().unwrap_or(0);
            let fresh = crate::family::load(client, me).await;
            upd(st, ctx, |s| {
                s.action_msg = Some(msg(r, tr!("Приглашение отменено.", "Invitation cancelled.")));
                s.family_group = Some(fresh);
            });
        }
        Cmd::WsVote { id, up } => {
            let r = a::ws_vote(client, id, up).await;
            upd(st, ctx, |s| s.action_msg = Some(msg(r, if up { tr!("Вы оценили мод: нравится.", "You rated the mod: like.") } else { tr!("Вы оценили мод: не нравится.", "You rated the mod: dislike.") })));
        }
        Cmd::WsFavorite { id, appid, add } => {
            let r = a::ws_favorite(client, id, appid, add).await;
            upd(st, ctx, |s| s.action_msg = Some(msg(r, if add { tr!("Добавлено в избранное.", "Added to favorites.") } else { tr!("Убрано из избранного.", "Removed from favorites.") })));
        }
        _ => {}
    }
}
