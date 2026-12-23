//! Steam product key activation (like "Games -> Activate a Product on Steam...").
//! The same request the page store.steampowered.com/account/registerkey makes.

use steam::steam_client::SteamClient;

/// Activation result.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyResult {
    /// Activated: what was added to the account.
    Ok(Vec<String>),
    Err(String),
}

/// Normalize a key: trimmed, upper case, inner spaces collapsed to one (the format is checked by Steam).
pub fn normalize(key: &str) -> String {
    key.trim().to_uppercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the key can be sent: not empty and only Latin letters, digits, dash and space. No
/// stricter check - Steam validates the key itself anyway.
pub fn looks_like_key(key: &str) -> bool {
    let k = key.trim();
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')
}

/// Clear explanation of a Steam refusal code (purchase_result_details).
pub fn explain(code: i64) -> String {
    match code {
        9 => tr!("Этот продукт уже есть на вашем аккаунте.", "This product is already on your account.").into(),
        13 => tr!("Ключ нельзя активировать в вашем регионе.", "The key cannot be activated in your region.").into(),
        14 => tr!("Неверный ключ: проверьте, что он введен без ошибок.", "Invalid key: check that it was entered without mistakes.").into(),
        15 => tr!("Ключ уже активирован на другом аккаунте.", "The key is already activated on another account.").into(),
        24 => tr!("Сначала нужна основная игра: это дополнение к ней.", "The base game is needed first: this is its DLC.").into(),
        36 | 50 => tr!("Это код для кошелька или другой платформы: активируйте его на странице кошелька Steam.", "This is a code for the wallet or another platform: redeem it on the Steam wallet page.").into(),
        53 => tr!("Слишком много попыток. Подождите час и попробуйте снова.", "Too many attempts. Wait an hour and try again.").into(),
        c => trf!("Steam отказал (код {c}).", "Steam refused (code {c})."),
    }
}

/// Parse the ajaxregisterkey response.
pub fn parse(body: &str) -> KeyResult {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return KeyResult::Err(tr!("Steam ответил непонятно (сессия устарела? войдите заново).", "Steam gave an unclear answer (session expired? log in again).").into());
    };
    let names: Vec<String> = v
        .get("purchase_receipt_info")
        .and_then(|r| r.get("line_items"))
        .and_then(|l| l.as_array())
        .map(|a| a.iter().filter_map(|i| i.get("line_item_description")?.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if v.get("success").and_then(|s| s.as_i64()) == Some(1) {
        return KeyResult::Ok(names);
    }
    let code = v.get("purchase_result_details").and_then(|c| c.as_i64()).unwrap_or(0);
    KeyResult::Err(explain(code))
}

pub async fn activate(client: &SteamClient, key: &str) -> KeyResult {
    let key = normalize(key);
    if !looks_like_key(&key) {
        return KeyResult::Err(tr!("В ключе Steam только латинские буквы, цифры и дефисы.", "A Steam key has only Latin letters, digits and dashes.").into());
    }
    let web = match crate::webapi::web_session(client).await {
        Ok(w) => w,
        Err(e) => return KeyResult::Err(trf!("Нет входа на сайт Steam: {e}", "Not logged in to the Steam website: {e}")),
    };
    let fields = [("product_key", key.clone()), ("sessionid", web.sessionid().to_string())];
    match web
        .post_form_text(
            "https://store.steampowered.com/account/ajaxregisterkey/",
            &fields,
            "https://store.steampowered.com/account/registerkey",
        )
        .await
    {
        Ok((200, body)) => parse(&body),
        Ok((status, _)) => KeyResult::Err(trf!("Steam ответил кодом {status} (войдите заново?).", "Steam answered with code {status} (log in again?).")),
        Err(e) => KeyResult::Err(trf!("Нет связи со Steam: {e:#}", "No connection to Steam: {e:#}")),
    }
}

/// The answer to a wallet code: the new balance or the reason of the refusal.
pub fn parse_wallet(body: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| tr!("Steam ответил непонятно (сессия устарела? войдите заново).", "Steam gave an unclear answer (session expired? log in again).").to_string())?;
    if v["success"].as_i64() == Some(1) {
        return Ok(v["formattednewwalletbalance"].as_str().unwrap_or("").to_string());
    }
    // The codes of refusals are those of product keys.
    Err(match v["detail"].as_i64().unwrap_or(0) {
        14 => tr!("Неверный код: проверьте, что он введен без ошибок.", "Invalid code: check that it was entered without mistakes.").into(),
        15 => tr!("Этот код уже использован.", "This code has already been used.").into(),
        c => explain(c),
    })
}

pub async fn redeem_wallet(client: &SteamClient, code: &str) -> Result<String, String> {
    let code = normalize(code);
    if !looks_like_key(&code) {
        return Err(tr!("В коде только латинские буквы, цифры и дефисы.", "The code has only Latin letters, digits and dashes.").into());
    }
    let web = crate::webapi::web_session(client).await.map_err(|e| trf!("Нет входа на сайт Steam: {e}", "Not logged in to the Steam website: {e}"))?;
    let fields = [("wallet_code", code), ("sessionid", web.sessionid().to_string())];
    match web.post_form_text("https://store.steampowered.com/account/ajaxredeemwalletcode/", &fields, "https://store.steampowered.com/account/redeemwalletcode").await {
        Ok((200, body)) => parse_wallet(&body),
        Ok((status, _)) => Err(trf!("Steam ответил кодом {status} (войдите заново?).", "Steam answered with code {status} (log in again?).")),
        Err(e) => Err(trf!("Нет связи со Steam: {e:#}", "No connection to Steam: {e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(normalize(" aaaaa-bbbbb-c1ccc \n"), "AAAAA-BBBBB-C1CCC");
        assert!(looks_like_key("AAAAA-BBBBB-C1CCC"));
        assert!(looks_like_key("AAAAA-BBBBB-CCCCC-DDDDD-EEEEE"));
        assert!(!looks_like_key("АААА-BBBBB-CCCCC")); // Cyrillic
        assert_eq!(
            parse(r#"{"success":1,"purchase_receipt_info":{"line_items":[{"packageid":1,"line_item_description":"Half-Life"}]}}"#),
            KeyResult::Ok(vec!["Half-Life".into()])
        );
        assert!(matches!(parse(r#"{"success":2,"purchase_result_details":9}"#), KeyResult::Err(e) if e.contains("уже есть")));
    }

    /// Live test: a deliberately wrong key (one failed attempt). Expected "Неверный ключ".
    #[test]
    #[ignore]
    fn activate_invalid_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let r = activate(&c, "AAAAA-BBBBB-CCCCC").await;
            println!("{r:?}");
        });
    }
}


#[cfg(test)]
mod key_format_tests {
    use super::{looks_like_key, normalize};

    #[test]
    fn formats() {
        assert!(looks_like_key("AAAAA-BBBBB-CCCCC"));
        assert!(looks_like_key("dfgdfg435"));
        assert!(looks_like_key(&normalize(" 237abcdghjlprst   23 ")));
        assert_eq!(normalize(" 237abcdghjlprst   23 "), "237ABCDGHJLPRST 23");
        assert!(!looks_like_key("2342342фываываыва"));
        assert!(!looks_like_key("   "));
    }
}

use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use eframe::egui;

impl LauncherApp {
    /// "Activate a key" window (Account -> Activate a key).
    pub(crate) fn key_window(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(mut input) = self.key_input.take() else { return };
        let mut open = true;
        let mut send = None;
        let mut refresh = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("vaporust_key"),
            crate::socialwin::viewport(tr!("Активировать ключ - Vaporust", "Activate a key - Vaporust"), [520.0, 340.0], [420.0, 300.0]),
            |ctx, _| {
                crate::winframe::title_bar_auto(ctx);
                // The same look as the sign-in page: a title, blue captions, a dark field and a big blue button.
                let frame = egui::Frame::none().fill(crate::theme::SIDEBAR()).inner_margin(egui::Margin::symmetric(24.0, 18.0));
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                    ui.label(egui::RichText::new(tr!("Активировать продукт", "Activate a product")).font(crate::theme::semibold(22.0)).color(egui::Color32::WHITE));
                    ui.label(
                        egui::RichText::new(tr!(
                            "Ключ добавит игру или дополнение в вашу библиотеку Steam. Подойдет ключ с коробки, из магазина или бандла.",
                            "The key adds a game or DLC to your Steam library. A key from a box, a store or a bundle works."
                        ))
                        .color(crate::theme::WEAK),
                    );
                    ui.add_space(14.0);
                    crate::loginui::caption(ui, tr!("КЛЮЧ ПРОДУКТА", "PRODUCT KEY"));
                    let valid = looks_like_key(&input);
                    let edit = crate::loginui::field(ui, &mut input, false, "AAAAA-BBBBB-CCCCC");
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(tr!(
                            "Например: AAAAA-BBBBB-CCCCC, AAAAA-BBBBB-CCCCC-DDDDD-EEEEE или 237ABCDGHJLPRST 23",
                            "For example: AAAAA-BBBBB-CCCCC, AAAAA-BBBBB-CCCCC-DDDDD-EEEEE or 237ABCDGHJLPRST 23"
                        ))
                        .size(12.0)
                        .color(crate::theme::WEAK),
                    );
                    ui.add_space(12.0);
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let ok = !net.key_busy && valid && net.account.is_some();
                    let w = ui.available_width();
                    let b = egui::Button::new(egui::RichText::new(tr!("Активировать", "Activate")).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE))
                        .fill(crate::theme::ACCENT())
                        .rounding(4.0)
                        .min_size(egui::vec2(w, 36.0));
                    if ui.add_enabled(ok, b).clicked() || (enter && ok) {
                        send = Some(normalize(&input));
                    }
                    ui.add_space(6.0);
                    if !input.trim().is_empty() && !valid {
                        ui.colored_label(
                            crate::theme::WARN,
                            tr!("В ключе Steam только латинские буквы, цифры и дефисы.", "A Steam key has only Latin letters, digits and dashes."),
                        );
                    }
                    if net.account.is_none() {
                        ui.weak(tr!("Нужен вход в аккаунт.", "An account login is needed."));
                    }
                    if net.key_busy {
                        ui.horizontal(|ui| {
                            crate::spin::spinner(ui);
                            ui.label(tr!("Активирую...", "Activating..."));
                        });
                    }
                    match &net.key_result {
                        Some(KeyResult::Ok(items)) => {
                            let what = if items.is_empty() { tr!("продукт", "product").to_string() } else { items.join(", ") };
                            ui.colored_label(crate::theme::GOOD, trf!("Готово: на аккаунт добавлено {what}.", "Done: {what} added to the account."));
                            refresh = true;
                        }
                        Some(KeyResult::Err(e)) => {
                            ui.colored_label(crate::theme::ERROR, e);
                        }
                        None => {}
                    }
                    ui.add_space(6.0);
                    ui.weak(tr!("Ключ проверяет сам Steam. После нескольких неверных ключей подряд Steam на час запрещает попытки.", "Steam checks the key itself. After several invalid keys in a row Steam blocks attempts for an hour."));
                });
                // Esc of this window, not of the main one.
                if ctx.input(|i| i.viewport().close_requested()) || crate::theme::esc(ctx) {
                    open = false;
                }
            },
        );
        if let Some(k) = send {
            self.key_refreshed = false;
            let _ = self.tx.send(Cmd::ActivateKey(k));
        }
        // A new game on the account - refresh the library once.
        if refresh && !self.key_refreshed {
            self.key_refreshed = true;
            let _ = self.tx.send(Cmd::RefreshLibrary);
        }
        if open {
            self.key_input = Some(input);
        }
    }
}

impl LauncherApp {
    /// "Redeem a Steam Wallet Code...".
    pub(crate) fn wallet_window(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(mut input) = self.wallet_input.take() else { return };
        let mut close = crate::theme::esc(ctx);
        let mut send = false;
        crate::theme::dialog(ctx, "wallet_code", tr!("Активировать код кошелька Steam", "Redeem a Steam Wallet Code"), 460.0, |ui| {
            ui.label(egui::RichText::new(tr!("Код с подарочной карты или чека Steam: деньги попадут в кошелек аккаунта.", "A code from a Steam gift card or receipt: the money goes to the account's wallet.")).color(crate::theme::WEAK));
            ui.add_space(8.0);
            let edit = crate::loginui::field(ui, &mut input, false, "AAAAA-BBBBB-CCCCC");
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ok = looks_like_key(&input) && !net.key_busy && net.account.is_some();
            match &net.wallet_result {
                Some(Ok(balance)) => {
                    ui.colored_label(crate::theme::GOOD, if balance.is_empty() { tr!("Готово: код принят.", "Done: the code was accepted.").to_string() } else { trf!("Готово. Баланс кошелька: {balance}", "Done. Wallet balance: {balance}") });
                }
                Some(Err(e)) => {
                    ui.colored_label(crate::theme::ERROR, e);
                }
                None if net.key_busy => {
                    crate::spin::spinner(ui);
                }
                None => {}
            }
            crate::theme::dialog_buttons(ui, |ui| {
                ui.add_enabled_ui(ok, |ui| {
                    send = crate::theme::accent_button(ui, tr!("Активировать", "Redeem")).clicked() || (enter && ok);
                });
                if ui.button(tr!("Закрыть", "Close")).clicked() {
                    close = true;
                }
            });
        });
        if send {
            let _ = self.tx.send(Cmd::RedeemWallet(input.clone()));
        }
        if close {
            // The new balance is shown next to the name.
            if matches!(net.wallet_result, Some(Ok(_))) {
                crate::nav::reset_wallet_asked();
                let _ = self.tx.send(Cmd::Inv(crate::invent::InvCmd::Wallet));
            }
        } else {
            self.wallet_input = Some(input);
        }
    }
}
