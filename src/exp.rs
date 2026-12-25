//! "Experimental features": actions that are barely tested live or visible to other
//! people (selling and trades, version pinning and rollback, comments, votes, awards, groups,
//! blocking, profile editing, badge crafting). Off by default; enabled in
//! "Settings -> Experimental" or by the question asked on the first click. The network thread
//! refuses to run them without the switch.

use crate::util::Locked as _;
use crate::net::Cmd;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set(v: bool) {
    ON.store(v, Ordering::Relaxed);
}

#[allow(non_snake_case)]
pub fn HINT() -> &'static str {
    tr!("Экспериментальная функция: перед первым использованием спросим, включить ли такие функции", "An experimental feature: before the first use you are asked whether to turn such features on")
}

/// What the user clicked while experimental features are off: the question window shows it.
static ASK: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Button of an experimental action. It looks like any other button; with the switch off a click
/// asks whether to turn experimental features on and does nothing else.
pub fn button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    gate(ui, text.into(), false)
}

pub fn small_button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    gate(ui, text.into(), true)
}

/// Asks to turn the features on for an action that is not one of our buttons (a menu item).
pub fn ask(name: &str) {
    *ASK.locked() = Some(name.to_string());
}

/// A click on a button of an experimental action drawn in its own way: true - do it; with the
/// features off the question is asked instead.
pub fn clicked(r: &egui::Response, name: &str) -> bool {
    if r.clicked() && !on() {
        ask(name);
        return false;
    }
    r.clicked()
}

fn gate(ui: &mut egui::Ui, text: egui::WidgetText, small: bool) -> egui::Response {
    let name = text.text().to_string();
    let b = egui::Button::new(text);
    let mut r = ui.add(if small { b.small() } else { b });
    if !on() {
        if r.clicked() {
            *ASK.locked() = Some(name);
            ui.close_menu();
            r.clicked = false;
            r.fake_primary_click = false;
        }
        r = r.on_hover_text(HINT());
    }
    r
}

/// Section tour: show the question.
pub fn tour_ask(name: Option<String>) {
    *ASK.locked() = name;
}

/// The question after a click on an experimental action. True - turn the features on.
/// The question is on the screen.
pub fn asking() -> bool {
    ASK.locked().is_some()
}

pub fn ask_window(ctx: &egui::Context) -> bool {
    let Some(name) = ASK.locked().clone() else { return false };
    let mut yes = false;
    let mut close = crate::theme::esc(ctx);
    crate::theme::dialog(ctx, "exp_ask", tr!("Экспериментальная функция", "Experimental feature"), 430.0, |ui| {
        ui.label(egui::RichText::new(name).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE));
        ui.add_space(4.0);
        ui.label(tr!("Такие действия мало проверены, а многие видны другим людям или тратят деньги и предметы: продажа и обмены, комментарии, оценки, награды, правка профиля.", "Such actions are little tested, and many are visible to other people or spend money and items: selling and trades, comments, ratings, awards, profile editing."));
        ui.weak(tr!("Выключить их можно в «Настройки -> Эксперименты».", "They can be turned off in \"Settings -> Experimental\"."));
        crate::theme::dialog_buttons(ui, |ui| {
            if crate::theme::accent_button(ui, tr!("Включить", "Turn on")).clicked() {
                yes = true;
                close = true;
            }
            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                close = true;
            }
        });
    });
    if close {
        *ASK.locked() = None;
    }
    yes
}

/// Explanation instead of a whole block of actions, with the button that turns them on.
pub fn note(ui: &mut egui::Ui, what: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.weak(trf!("{what} - экспериментальная функция, сейчас выключена.", "{what} is an experimental feature and is turned off now."));
        if ui.button(tr!("Включить...", "Turn on...")).clicked() {
            *ASK.locked() = Some(what.to_string());
        }
    });
}

/// Commands the network thread runs only with the switch on.
pub fn guarded(cmd: &Cmd) -> bool {
    use crate::social::SocialCmd;
    use crate::store::StoreCmd;
    use crate::trade::MarketCmd;
    if let Cmd::Market(MarketCmd::Econ(e)) = cmd {
        return e.spends();
    }
    matches!(
        cmd,
        Cmd::GroupMembership { .. }
            | Cmd::GroupDo { .. }
            | Cmd::ThreadPost { .. }
            | Cmd::PostStatus(..)
            | Cmd::EventVote(..)
            | Cmd::ThreadDelete { .. }
            | Cmd::ShotVote { .. }
            | Cmd::CommReply { .. }
            | Cmd::CommSubscribe(..)
            | Cmd::NewsVote { up: Some(_), .. }
            | Cmd::CreateTopic { .. }
            | Cmd::Award { .. }
            | Cmd::ReviewSave { .. }
            | Cmd::WishlistReorder(_)
            | Cmd::FamilyDo(_)
            | Cmd::LookSet(_)
            | Cmd::ShowcasesSave(_)
            | Cmd::WsVote { .. }
            | Cmd::WsFavorite { .. }
            | Cmd::Downgrade { .. }
            | Cmd::ProfileEditSave(_)
            | Cmd::PrivacySave(_)
            | Cmd::AvatarUpload(_)
            | Cmd::CraftBadge { .. }
            | Cmd::DeleteShot { .. }
            | Cmd::ShotCaption { .. }
            | Cmd::GroupLeave(_)
            | Cmd::Social(SocialCmd::Block(..))
            | Cmd::Store(StoreCmd::ReviewVote { .. })
            | Cmd::Store(StoreCmd::FollowCurator(..))
            | Cmd::Store(StoreCmd::Tag { .. })
            | Cmd::Market(
                MarketCmd::Sell { .. } | MarketCmd::RemoveListing { .. } | MarketCmd::CancelOrder { .. } | MarketCmd::Offer { .. }
            )
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn guard_list() {
        use crate::net::Cmd;
        assert!(super::guarded(&Cmd::WsVote { id: 1, up: true }));
        assert!(super::guarded(&Cmd::Social(crate::social::SocialCmd::Block(1, true))));
        assert!(!super::guarded(&Cmd::Social(crate::social::SocialCmd::AddFriend(1))));
        assert!(!super::guarded(&Cmd::RefreshLibrary));
        assert!(!super::guarded(&Cmd::SendChat { to: 1, text: "x".into() }));
    }
}
