//! The store search and catalogue page: rows or capsules on the left, Steam's own filters on the right.
//! Names and values of the filters come from the search page itself, so they are always complete and
//! in the language of the store.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, Color32, FontId, RichText};

use crate::net::Cmd;
use crate::store::{self, StoreCmd};
use crate::storewin::look::{big_row, card, Acts, Mine};
use crate::storewin::{Page, StoreWin};
use crate::theme;

/// One filter group of the search page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Group {
    pub title: String,
    /// Parameter of the search address; every row of the group has the same one.
    pub param: String,
    /// (value, name); an empty value is a heading inside the group.
    pub rows: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Filters {
    pub groups: Vec<Group>,
    /// Steps of the price slider: (value of "maxprice", label); the last one is "any price".
    pub prices: Vec<(String, String)>,
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    crate::util::between(s, a, b)
}

pub fn parse_filters(html: &str) -> Filters {
    let mut out = Filters::default();
    for chunk in html.split("data-collapse-name=\"").skip(1) {
        // The page goes on after the last group: its rows end where the footer begins.
        let chunk = chunk.split("id=\"footer\"").next().unwrap_or(chunk);
        let Some((head, body)) = chunk.split_once("block_content") else { continue };
        let title = between(head, "class=\"block_header", "</div>").and_then(|t| t.rsplit('>').next()).unwrap_or("").trim();
        let mut g = Group { title: crate::util::html_unescape(title), ..Default::default() };
        let mut rest = body;
        loop {
            let row = rest.find("<div class=\"tab_filter_control_row");
            let sub = rest.find("<div class=\"block_header\"><div>");
            match (row, sub) {
                (r, Some(s)) if r.is_none_or(|r| s < r) => {
                    rest = &rest[s + 31..];
                    let name = rest.split('<').next().unwrap_or("").trim();
                    g.rows.push((String::new(), crate::util::html_unescape(name)));
                }
                (Some(r), _) => {
                    rest = &rest[r + 10..];
                    let tag = rest.split('>').next().unwrap_or("");
                    let get = |k: &str| between(tag, k, "\"").unwrap_or("");
                    let (param, value) = (get("data-param=\""), get("data-value=\""));
                    // "On sale" and "hide free" are switches next to the price.
                    if value != "__toggle" && !value.is_empty() {
                        g.param = param.to_string();
                        g.rows.push((value.to_string(), crate::util::html_unescape(get("data-loc=\""))));
                    }
                }
                _ => break,
            }
        }
        if !g.param.is_empty() && !g.title.is_empty() {
            out.groups.push(g);
        }
    }
    if let Some(v) = between(html, "rgPriceStopData = ", ";").and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok()) {
        for p in v.as_array().into_iter().flatten() {
            let value = match &p["price"] {
                serde_json::Value::Null => String::new(),
                serde_json::Value::String(s) => s.clone(),
                n => n.to_string(),
            };
            out.prices.push((value, p["label"].as_str().unwrap_or("").to_string()));
        }
    }
    out
}

pub async fn load_filters(cc: &str) -> Result<Filters, String> {
    let http = steam::core::net::steam_web_client().map_err(|e| e.to_string())?;
    let url = format!("https://store.steampowered.com/search/?term=&cc={cc}&l={}", crate::lang::steam());
    let html = http.get(url).send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;
    let f = parse_filters(&html);
    if f.groups.is_empty() {
        return Err(tr!("Steam не прислал фильтры", "Steam did not send the filters").into());
    }
    Ok(f)
}

/// What is chosen on one list.
#[derive(Clone, Default, PartialEq)]
pub struct Opts {
    pub sort: usize,
    pub sale: bool,
    pub hide_free: bool,
    /// Value of "maxprice"; empty - any.
    pub price: String,
    /// (parameter, value).
    pub on: BTreeSet<(String, String)>,
    /// Excluded tags.
    pub off: BTreeSet<String>,
}

impl Opts {
    fn any(&self) -> bool {
        self.sale || self.hide_free || !self.price.is_empty() || !self.on.is_empty() || !self.off.is_empty()
    }
}

const SORTS: [&str; 7] = ["", "Released_DESC", "Name_ASC", "Price_ASC", "Price_DESC", "Reviews_DESC", "DeckCompatDate_DESC"];

fn sort_name(i: usize) -> &'static str {
    match i {
        0 => tr!("По соответствию", "Relevance"),
        1 => tr!("По дате выхода", "Release date"),
        2 => tr!("По названию", "Name"),
        3 => tr!("Сначала дешевые", "Lowest price"),
        4 => tr!("Сначала дорогие", "Highest price"),
        5 => tr!("По обзорам", "User reviews"),
        _ => tr!("По дате проверки на Steam Deck", "Steam Deck compatibility review date"),
    }
}

/// The search address: the filter of the list itself plus what is chosen on the right.
pub fn build(base: &str, o: &Opts) -> String {
    let mut parts: Vec<(String, String)> = base.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let mut add = |k: &str, v: &str| match parts.iter_mut().find(|p| p.0 == k) {
        Some(p) if p.1.split("%2C").any(|x| x == v) => {}
        Some(p) => p.1 = format!("{}%2C{v}", p.1),
        None => parts.push((k.to_string(), v.to_string())),
    };
    for (k, v) in &o.on {
        add(k, v);
    }
    for v in &o.off {
        add("untags", v);
    }
    let mut set = |k: &str, v: &str| {
        if !v.is_empty() {
            parts.retain(|p| p.0 != k);
            parts.push((k.into(), v.into()));
        }
    };
    set("sort_by", SORTS[o.sort.min(SORTS.len() - 1)]);
    set("maxprice", &o.price);
    set("specials", if o.sale { "1" } else { "" });
    set("hidef2p", if o.hide_free { "1" } else { "" });
    parts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// State of the page between frames: choices of every opened list, texts of the small search fields.
#[derive(Default)]
pub struct Ui {
    opts: HashMap<String, Opts>,
    typed: HashMap<String, String>,
    pub capsules: bool,
    pub hide_owned: bool,
    pub hide_wished: bool,
    pub show_ignored: bool,
}

/// A row with a check box; tags also have "exclude" at the right end. (picked now, excluded now) after a click.
fn option(ui: &mut egui::Ui, name: &str, on: bool, off: Option<bool>) -> Option<(bool, bool)> {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let excluded = off == Some(true);
    let hot = resp.hovered();
    let p = ui.painter();
    if hot || on || excluded {
        p.rect_filled(r, 2.0, if on || excluded { theme::SELECTED() } else { theme::BUTTON() });
    }
    let b = egui::Rect::from_center_size(egui::pos2(r.left() + 14.0, r.center().y), egui::vec2(13.0, 13.0));
    p.rect_filled(b, 2.0, if on { theme::ACCENT() } else { theme::TOP() });
    p.rect_stroke(b, 2.0, egui::Stroke::new(1.0_f32, if on { theme::ACCENT() } else { theme::DIM }));
    if on {
        theme::icon_check(p, b.shrink(2.0), Color32::WHITE);
    }
    let room = r.width() - 32.0 - if off.is_some() { 26.0 } else { 0.0 };
    let color = if excluded { theme::ERROR } else if on || hot { Color32::WHITE } else { theme::TEXT };
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), FontId::proportional(12.5), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let g = p.layout_job(job);
    p.galley(egui::pos2(r.left() + 27.0, r.center().y - g.size().y / 2.0), g, color);
    if off.is_some() {
        let m = egui::Rect::from_center_size(egui::pos2(r.right() - 13.0, r.center().y), egui::vec2(17.0, 17.0));
        let x = ui.interact(m, resp.id.with("not"), egui::Sense::click()).on_hover_text(tr!("Исключить игры с этой меткой", "Exclude games with this tag"));
        let c = if excluded || x.hovered() { theme::ERROR } else { theme::DIM };
        ui.painter().line_segment([m.center() - egui::vec2(5.0, 0.0), m.center() + egui::vec2(5.0, 0.0)], egui::Stroke::new(2.0_f32, c));
        if x.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            return Some((false, !excluded));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked().then_some((!on, false))
}

/// The column of filters.
fn panel(ui: &mut egui::Ui, f: Option<&Result<Filters, String>>, o: &mut Opts, typed: &mut HashMap<String, String>, prefs: (&mut bool, &mut bool, &mut bool)) {
    /// Rows shown at once in a long group; the rest are found by typing.
    const SHOWN: usize = 10;
    let head = |t: &str| RichText::new(t).size(12.5).color(theme::TEXT2);
    let gap = |ui: &mut egui::Ui| ui.spacing_mut().item_spacing.y = 1.0;
    egui::CollapsingHeader::new(head(tr!("Цена", "Price"))).id_salt("sf_price").default_open(true).show_unindented(ui, |ui| {
        if let Some(Ok(f)) = f.filter(|f| f.as_ref().is_ok_and(|f| f.prices.len() > 1)) {
            let last = f.prices.len() - 1;
            let mut i = f.prices.iter().position(|p| p.0 == o.price).unwrap_or(last);
            ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(60.0);
            let e = ui.add(egui::Slider::new(&mut i, 0..=last).show_value(false).trailing_fill(true));
            // The list is asked for when the handle is let go, not on every step.
            let id = egui::Id::new("sf_price_drag");
            if e.dragged() {
                ui.data_mut(|d| d.insert_temp(id, i));
            } else if let Some(i) = ui.data_mut(|d| d.remove_temp::<usize>(id)) {
                o.price = f.prices[i].0.clone();
            } else if e.changed() {
                o.price = f.prices[i].0.clone();
            }
            let at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(i).min(last);
            ui.vertical_centered(|ui| ui.label(RichText::new(&f.prices[at].1).size(12.5).color(Color32::WHITE)));
        }
        gap(ui);
        if let Some((on, _)) = option(ui, tr!("Со скидкой", "Special offers"), o.sale, None) {
            o.sale = on;
        }
        if let Some((on, _)) = option(ui, tr!("Скрыть бесплатные игры", "Hide free to play items"), o.hide_free, None) {
            o.hide_free = on;
        }
    });
    egui::CollapsingHeader::new(head(tr!("Предпочтения", "Preferences"))).id_salt("sf_prefs").default_open(true).show_unindented(ui, |ui| {
        gap(ui);
        for (v, name) in [
            (prefs.0, tr!("Скрыть игры из библиотеки", "Hide items in my library")),
            (prefs.1, tr!("Скрыть игры из желаемого", "Hide items in my wishlist")),
            (prefs.2, tr!("Показать скрытые мной", "Show the ones I ignored")),
        ] {
            if let Some((on, _)) = option(ui, name, *v, None) {
                *v = on;
            }
        }
    });
    let f = match f {
        None => {
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).size(12.0).color(theme::WARN));
            return;
        }
        Some(Ok(f)) => f,
    };
    // Languages are first on the page, but the least used: they go last, as Steam shows them.
    let mut groups: Vec<&Group> = f.groups.iter().filter(|g| g.param != "supportedlang").collect();
    groups.extend(f.groups.iter().filter(|g| g.param == "supportedlang"));
    for g in groups {
        let mine = o.on.iter().filter(|x| x.0 == g.param).count() + if g.param == "tags" { o.off.len() } else { 0 };
        let title = if mine > 0 { format!("{} ({mine})", g.title) } else { g.title.clone() };
        let open = matches!(g.param.as_str(), "tags" | "category1" | "category3") || mine > 0;
        egui::CollapsingHeader::new(head(&title)).id_salt(("sf", &g.param)).default_open(open).show_unindented(ui, |ui| {
            gap(ui);
            let long = g.rows.len() > 25;
            let q = if long {
                let t = typed.entry(g.param.clone()).or_default();
                theme::search_field(ui, t, tr!("Найти", "Find"), ui.available_width());
                ui.add_space(3.0);
                t.trim().to_lowercase()
            } else {
                String::new()
            };
            let (mut shown, mut left) = (0, 0);
            for (value, name) in &g.rows {
                if value.is_empty() {
                    ui.add_space(5.0);
                    ui.label(RichText::new(name).size(11.5).color(theme::DIM));
                    continue;
                }
                let key = (g.param.clone(), value.clone());
                let on = o.on.contains(&key);
                let off = (g.param == "tags").then(|| o.off.contains(value));
                let picked = on || off == Some(true);
                if long && !picked && (shown >= SHOWN || !name.to_lowercase().contains(&q)) {
                    left += 1;
                    continue;
                }
                shown += usize::from(!picked);
                if let Some((on, off)) = option(ui, name, on, off) {
                    o.on.remove(&key);
                    o.off.remove(value);
                    if on {
                        o.on.insert(key);
                    }
                    if off {
                        o.off.insert(value.clone());
                    }
                }
            }
            if left > 0 && q.is_empty() {
                ui.label(RichText::new(trf!("и еще {left}: начните вводить название", "and {left} more: start typing a name")).size(11.5).color(theme::DIM));
            }
        });
    }
}

/// Chosen filters as chips over the list; a click removes one.
fn chips(ui: &mut egui::Ui, f: Option<&Filters>, o: &mut Opts) {
    let name = |k: &str, v: &str| f.and_then(|f| f.groups.iter().find(|g| g.param == k)?.rows.iter().find(|r| r.0 == v).map(|r| r.1.clone())).unwrap_or_else(|| v.to_string());
    let chip = |ui: &mut egui::Ui, text: String| ui.add(egui::Button::new(RichText::new(format!("{text}  ×")).size(12.0)).small()).on_hover_text(tr!("Убрать", "Remove")).clicked();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
        if o.sale && chip(ui, tr!("Со скидкой", "Special offers").into()) {
            o.sale = false;
        }
        if o.hide_free && chip(ui, tr!("Без бесплатных", "No free to play").into()) {
            o.hide_free = false;
        }
        if !o.price.is_empty() {
            let label = f.and_then(|f| f.prices.iter().find(|p| p.0 == o.price)).map_or(o.price.clone(), |p| p.1.clone());
            if chip(ui, label) {
                o.price.clear();
            }
        }
        for k in o.on.clone() {
            if chip(ui, name(&k.0, &k.1)) {
                o.on.remove(&k);
            }
        }
        for v in o.off.clone() {
            if chip(ui, trf!("кроме: {}", "not: {}", name("tags", &v))) {
                o.off.remove(&v);
            }
        }
        if theme::text_link(ui, tr!("Сбросить все", "Clear all")).clicked() {
            *o = Opts { sort: o.sort, ..Default::default() };
        }
    });
}

/// A list of the store catalogue (a search, a tag, a developer, "free"...); the next pages load while
/// scrolling.
pub(crate) fn page(ui: &mut egui::Ui, title: &str, base: &str, w: &mut StoreWin, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    const WIDTH: f32 = 1180.0;
    const SIDE: f32 = 236.0;
    if st.filters.is_none() && st.first_ask("search filters") {
        acts.cmds.push(Cmd::Store(StoreCmd::Filters));
    }
    let look = &mut w.search;
    let mut o = look.opts.get(base).cloned().unwrap_or_default();
    let before = o.clone();
    let q = build(base, &o);
    if !st.browse.contains_key(&q) && st.first_ask(format!("browse {q}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: 0 }));
    }
    if st.ignored.is_none() && st.first_ask("userdata") {
        acts.cmds.push(Cmd::Store(StoreCmd::IgnoredList));
    }
    let b = st.browse.get(&q).cloned().unwrap_or(store::Browse { loading: true, ..Default::default() });
    let ignored = |id: &u32| st.ignored.as_ref().is_some_and(|s| s.contains(id));
    let ids: Vec<u32> = b
        .ids
        .iter()
        .copied()
        .filter(|id| !look.hide_owned || !m.owned.contains(id))
        .filter(|id| !look.hide_wished || !m.wish.contains(id))
        .filter(|id| look.show_ignored || !ignored(id))
        .collect();
    let filters = st.filters.as_ref();
    let ready = filters.and_then(|f| f.as_ref().ok());
    let area = ui.available_rect_before_wrap();
    let width = area.width().min(WIDTH);
    let x = area.left() + (area.width() - width) / 2.0;
    // A narrow window: the filters open from a button.
    let side = width > 700.0;
    if side {
        let r = egui::Rect::from_min_max(egui::pos2(x + width - SIDE, area.top()), egui::pos2(x + width, area.bottom()));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("sf_side"));
        egui::ScrollArea::vertical().id_salt(("sf_scroll", base)).auto_shrink([false, false]).show(&mut c, |ui| {
            ui.set_max_width(SIDE - 16.0);
            ui.add_space(8.0);
            panel(ui, filters, &mut o, &mut look.typed, (&mut look.hide_owned, &mut look.hide_wished, &mut look.show_ignored));
            ui.add_space(16.0);
        });
    }
    let r = egui::Rect::from_min_max(egui::pos2(x, area.top()), egui::pos2(x + width - if side { SIDE + 12.0 } else { 0.0 }, area.bottom()));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("sf_list"));
    let ui = &mut c;
    theme::page_head(ui, None, title, |ui| {
        egui::ComboBox::from_id_salt("browse_sort").selected_text(sort_name(o.sort)).width(170.0).show_ui(ui, |ui| {
            for i in 0..SORTS.len() {
                ui.selectable_value(&mut o.sort, i, sort_name(i));
            }
        });
        if theme::icon_button(ui, theme::icon_grid, look.capsules).on_hover_text(tr!("Карточками", "As capsules")).clicked() {
            look.capsules = !look.capsules;
        }
        if !side {
            ui.menu_button(tr!("Фильтры", "Filters"), |ui| {
                ui.set_width(SIDE);
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| panel(ui, filters, &mut o, &mut look.typed, (&mut look.hide_owned, &mut look.hide_wished, &mut look.show_ignored)));
            });
        }
    });
    if o.any() {
        chips(ui, ready, &mut o);
    }
    if b.total > 0 {
        let hidden = b.ids.len() - ids.len();
        ui.horizontal_wrapped(|ui| {
            let mut t = trf!("Найдено: {}", "Found: {}", store::group_digits(b.total.into()));
            if hidden > 0 {
                t += &trf!(" · скрыто по вашим предпочтениям: {hidden}", " · {hidden} excluded based on your preferences");
            }
            ui.label(RichText::new(t).size(12.5).color(theme::WEAK));
            if hidden > 0 && theme::text_link(ui, tr!("Показать все", "Show all")).clicked() {
                (look.hide_owned, look.hide_wished, look.show_ignored) = (false, false, true);
            }
        });
    }
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt(("browse", &q)).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(r.width() - 12.0);
        let mut visit = |ui: &mut egui::Ui, id: u32, cw: Option<f32>| {
            if !st.apps.contains_key(&id) {
                acts.missing.push(id);
            }
            let resp = match cw {
                Some(cw) => card(ui, id, st.apps.get(&id), cw, m),
                None => big_row(ui, 78.0, id, st.apps.get(&id), None, None, false, m, acts),
            };
            if resp.clicked() {
                acts.page = Some(Page::Game(id));
            }
        };
        if look.capsules {
            const GAP: f32 = 10.0;
            let width = ui.available_width();
            let n = (((width + GAP) / (214.0 + GAP)).floor() as usize).max(2);
            let cw = (width + GAP) / n as f32 - GAP;
            for line in ids.chunks(n) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for id in line {
                        visit(ui, *id, Some(cw));
                    }
                });
                ui.add_space(GAP - ui.spacing().item_spacing.y);
            }
        } else {
            ui.spacing_mut().item_spacing.y = 2.0;
            for id in &ids {
                visit(ui, *id, None);
            }
        }
        if b.loading {
            crate::spin::spinner(ui);
        } else if let Some(e) = &b.error {
            ui.label(RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WARN));
            if ui.button(tr!("Повторить", "Try again")).clicked() {
                acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: b.next }));
            }
        } else if b.total == 0 {
            theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), tr!("Попробуйте другие слова или уберите фильтры.", "Try other words or remove the filters."));
        } else if b.next < b.total {
            // The end of the list is near the screen: the next 50 games.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
            if ui.is_rect_visible(r.expand(500.0)) && st.first_ask(format!("browse {q} {}", b.next)) {
                acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: b.next }));
            }
        }
        ui.add_space(16.0);
    });
    if o != before {
        look.opts.insert(base.to_string(), o);
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_filters() {
        let html = r#"data-collapse-name="price"> <div class="block_header labs"> <div>Price</div> </div> <div class="block_content"> <script>var rgPriceStopData = [{"price":"free","label":"Free"},{"price":40,"label":"Under 40"},{"price":null,"label":"Any Price"}];</script>
<div class="tab_filter_control_row " data-param="specials" data-value="__toggle" data-loc="Special Offers"></div></div>
data-collapse-name="tags"> <div role="button" class="block_header labs_block_header"> <div>Tags</div> </div> <div class="block_content"><div class="tab_filter_control_row " data-param="tags" data-value="19" data-loc="Action &amp; Co"> </div></div>
data-collapse-name="accessibilityfeatures"> <div class="block_header"><div>Accessibility</div></div> <div class="block_content"> <div class="block_header"><div>Visual</div></div> <div class="tab_filter_control_row " data-param="accessibility" data-value="64" data-loc="Text Size"></div>"#;
        let f = parse_filters(html);
        assert_eq!(f.prices, vec![("free".into(), "Free".into()), ("40".into(), "Under 40".into()), (String::new(), "Any Price".into())]);
        assert_eq!(f.groups.len(), 2);
        assert_eq!((f.groups[0].title.as_str(), f.groups[0].rows[0].clone()), ("Tags", ("19".into(), "Action & Co".into())));
        assert_eq!(f.groups[1].rows, vec![(String::new(), "Visual".into()), ("64".into(), "Text Size".into())]);
    }

    #[test]
    fn builds_the_address() {
        let mut o = Opts::default();
        assert_eq!(build("tags=19", &o), "tags=19");
        o.on.insert(("tags".into(), "492".into()));
        o.on.insert(("os".into(), "win".into()));
        o.off.insert("21".into());
        o.price = "free".into();
        o.sort = 5;
        assert_eq!(build("tags=19&sort_by=Released_DESC", &o), "tags=19%2C492&os=win&untags=21&sort_by=Reviews_DESC&maxprice=free");
    }
}
