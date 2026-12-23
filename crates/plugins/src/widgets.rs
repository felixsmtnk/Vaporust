//! What a page consists of. A script gives a list of maps, `#{type: "text", text: "Hello"}`; here it
//! becomes [`Widget`]s, with a limit on how many there are and how deep they nest.

use rhai::{Array, Dynamic, Map};

pub(crate) const MAX_WIDGETS: usize = 500;
/// Boxes inside boxes.
pub(crate) const MAX_DEPTH: usize = 7;
/// Points of a chart.
const MAX_POINTS: usize = 500;
/// Choices in a list or in tabs.
const MAX_OPTIONS: usize = 50;
const MAX_ROWS: usize = 500;
const MAX_COLUMNS: usize = 12;
/// Numbers beyond this are no use on a page and break the arithmetic of sliders and charts.
const MAX_NUMBER: f64 = 1e15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    Line,
    Bar,
}

/// What a colour means; the theme picks the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Good,
    Warn,
    Bad,
}

impl Tone {
    fn parse(s: &str) -> Self {
        match s {
            "accent" => Self::Accent,
            "good" | "success" | "green" => Self::Good,
            "warn" | "warning" | "yellow" => Self::Warn,
            "bad" | "danger" | "error" | "red" => Self::Bad,
            _ => Self::Neutral,
        }
    }
}

/// A choice: its value and what is written on it.
pub type Choice = (String, String);

#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    Heading(String),
    Text(String),
    Muted(String),
    Separator,
    Button { id: String, text: String },
    Input { id: String, value: String, hint: String },
    Toggle { id: String, text: String, value: bool },
    Select { id: String, label: String, options: Vec<Choice>, value: String },
    Slider { id: String, label: String, min: f64, max: f64, step: f64, value: f64 },
    Tabs { id: String, items: Vec<Choice>, value: String },
    /// To a page of the program, or with "url" to a Steam page.
    Link { text: String, page: String, arg: Option<String> },
    /// A game with its picture.
    Game(u32),
    Image { url: String, width: f32, height: f32 },
    Avatar { steam_id: u64, size: f32 },
    /// A line with a name and a value.
    Stat { label: String, value: String },
    /// A big number, and how it changed.
    Metric { label: String, value: String, change: Option<String>, tone: Tone, hint: String },
    Pill(String),
    Badge { text: String, tone: Tone },
    /// 0 to 1.
    Progress(f32),
    Table { columns: Vec<String>, rows: Vec<Vec<String>> },
    Chart { kind: ChartKind, values: Vec<f64>, labels: Vec<String>, height: f32 },
    /// A small line chart inside a row or a box.
    Sparkline(Vec<f64>),
    Loading(String),
    /// Nothing to show yet.
    Empty { title: String, text: String },
    Row(Vec<Widget>),
    /// A box with an optional title.
    Card { title: String, items: Vec<Widget> },
    Section { title: String, items: Vec<Widget> },
    Grid { columns: usize, items: Vec<Widget> },
    /// Text shown while the mouse is over a widget.
    Tooltip { text: String, item: Box<Widget> },
}

/// The page a script returned. What is no widget is left out.
pub(crate) fn read(page: Dynamic) -> Vec<Widget> {
    let mut left = MAX_WIDGETS;
    list(Some(page), MAX_DEPTH, &mut left)
}

fn list(d: Option<Dynamic>, depth: usize, left: &mut usize) -> Vec<Widget> {
    array(d).into_iter().map_while(|d| (*left > 0).then(|| widget(d, depth, left))).flatten().collect()
}

fn array(d: Option<Dynamic>) -> Array {
    d.and_then(|d| d.try_cast::<Array>()).unwrap_or_default()
}

fn number(d: &Dynamic) -> Option<f64> {
    d.as_float().ok().or_else(|| d.as_int().ok().map(|i| i as f64)).filter(|x| x.is_finite()).map(|x| x.clamp(-MAX_NUMBER, MAX_NUMBER))
}

/// The map of one widget.
struct Fields(Map);

impl Fields {
    fn get(&self, key: &str) -> Option<&Dynamic> {
        self.0.get(key).filter(|v| !v.is_unit())
    }

    fn text(&self, key: &str) -> String {
        self.get(key).map(|v| v.to_string()).unwrap_or_default()
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(number)
    }

    fn size(&self, key: &str, usual: f64, range: (f64, f64)) -> f32 {
        self.number(key).unwrap_or(usual).clamp(range.0, range.1) as f32
    }

    fn array(&self, key: &str) -> Array {
        array(self.get(key).cloned())
    }

    fn numbers(&self, key: &str) -> Vec<f64> {
        self.array(key).iter().filter_map(number).take(MAX_POINTS).collect()
    }

    /// `["a", "b"]` or `[#{value, label}]`.
    fn choices(&self, key: &str) -> Vec<Choice> {
        let choice = |d: Dynamic| match d.as_map_ref() {
            Ok(m) => {
                let value = m.get("value")?.to_string();
                let label = m.get("label").or_else(|| m.get("text")).map_or_else(|| value.clone(), |l| l.to_string());
                Some((value, label))
            }
            Err(_) => Some((d.to_string(), d.to_string())),
        };
        self.array(key).into_iter().filter_map(choice).take(MAX_OPTIONS).collect()
    }

    /// The picked choice; the first one if the script named none of them.
    fn picked(&self, of: &[Choice]) -> String {
        let value = self.text("value");
        if of.iter().any(|(v, _)| *v == value) { value } else { of.first().map(|c| c.0.clone()).unwrap_or_default() }
    }
}

fn widget(d: Dynamic, depth: usize, left: &mut usize) -> Option<Widget> {
    let f = Fields(d.try_cast::<Map>()?);
    let kind = f.text("type");
    if depth <= 1 && matches!(kind.as_str(), "row" | "card" | "section" | "grid" | "tooltip") {
        return None;
    }
    // Counted before what is inside it.
    *left -= 1;
    let inside = |left: &mut usize| list(f.get("items").cloned(), depth - 1, left);
    let w = match kind.as_str() {
        "heading" => Widget::Heading(f.text("text")),
        "text" => Widget::Text(f.text("text")),
        "muted" => Widget::Muted(f.text("text")),
        "separator" | "divider" => Widget::Separator,
        "button" => Widget::Button { id: f.text("id"), text: f.text("text") },
        "input" => Widget::Input { id: f.text("id"), value: f.text("value"), hint: f.text("hint") },
        "toggle" | "checkbox" => Widget::Toggle { id: f.text("id"), text: f.text("text"), value: f.get("value").is_some_and(|v| v.as_bool() == Ok(true)) },
        "select" => {
            let options = f.choices("options");
            Widget::Select { id: f.text("id"), label: f.text("label"), value: f.picked(&options), options }
        }
        "tabs" => {
            let items = f.choices(if f.get("items").is_some() { "items" } else { "options" });
            Widget::Tabs { id: f.text("id"), value: f.picked(&items), items }
        }
        "slider" => {
            let min = f.number("min").unwrap_or(0.0);
            let max = f.number("max").unwrap_or(100.0).max(min);
            // At most a thousand steps, or it could not be moved with a controller.
            let step = f.number("step").unwrap_or((max - min) / 100.0).max((max - min) / 1000.0).max(f64::EPSILON);
            Widget::Slider { id: f.text("id"), label: f.text("label"), min, max, step, value: f.number("value").unwrap_or(min).clamp(min, max) }
        }
        "link" => Widget::Link { text: f.text("text"), page: f.text("page"), arg: f.get("arg").map(|v| v.to_string()) },
        "game" => Widget::Game(f.get("app_id").and_then(|v| v.as_int().ok()).and_then(|id| u32::try_from(id).ok())?),
        "image" => Widget::Image { url: f.text("url"), width: f.size("width", 240.0, (16.0, 1200.0)), height: f.size("height", 135.0, (16.0, 1200.0)) },
        "avatar" => Widget::Avatar { steam_id: f.text("steam_id").parse().unwrap_or(0), size: f.size("size", 48.0, (16.0, 256.0)) },
        "stat" => Widget::Stat { label: f.text("label"), value: f.text("value") },
        "metric" => {
            let change = f.text("change");
            let tone = match f.get("tone") {
                Some(t) => Tone::parse(&t.to_string()),
                None if change.starts_with('-') => Tone::Bad,
                None if change.starts_with('+') => Tone::Good,
                None => Tone::Neutral,
            };
            Widget::Metric { label: f.text("label"), value: f.text("value"), change: Some(change).filter(|c| !c.is_empty()), tone, hint: f.text("hint") }
        }
        "pill" => Widget::Pill(f.text("text")),
        "badge" => Widget::Badge { text: f.text("text"), tone: Tone::parse(&f.text("tone")) },
        "progress" => Widget::Progress(f.size("value", 0.0, (0.0, 1.0))),
        "table" => {
            let cells = |a: Array| a.iter().map(|c| c.to_string()).take(MAX_COLUMNS).collect::<Vec<_>>();
            Widget::Table { columns: cells(f.array("columns")), rows: f.array("rows").into_iter().take(MAX_ROWS).map(|r| cells(array(Some(r)))).collect() }
        }
        "chart" => Widget::Chart {
            kind: if f.text("kind") == "bar" { ChartKind::Bar } else { ChartKind::Line },
            values: f.numbers("values"),
            labels: f.array("labels").iter().map(|l| l.to_string()).take(MAX_POINTS).collect(),
            height: f.size("height", 160.0, (60.0, 600.0)),
        },
        "sparkline" => Widget::Sparkline(f.numbers("values")),
        "loading" => Widget::Loading(f.text("text")),
        "empty_state" | "empty" => Widget::Empty { title: f.text("title"), text: f.text("text") },
        "row" => Widget::Row(inside(left)),
        "card" => Widget::Card { title: f.text("title"), items: inside(left) },
        "section" => Widget::Section { title: f.text("title"), items: inside(left) },
        "grid" => Widget::Grid { columns: f.size("columns", 2.0, (1.0, 6.0)) as usize, items: inside(left) },
        "tooltip" if *left > 0 => Widget::Tooltip { text: f.text("text"), item: Box::new(widget(f.get("item").cloned()?, depth - 1, left)?) },
        _ => return None,
    };
    Some(w)
}
