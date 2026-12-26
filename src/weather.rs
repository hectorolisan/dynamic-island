//! Weather tab, from Open-Meteo. Off, with no connection at all, until the user picks a city in it.
use crate::clock::WEEKDAYS;
use crate::i18n::{self, Lang, t};
use crate::icons::Icon;
use crate::poll::{self, Shared};
use crate::theme::{self, Palette};
use crate::{github, widgets};
use chrono::{Datelike, NaiveDate};
use eframe::egui::{self, Align2, FontId, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const FRESH: Duration = Duration::from_secs(30 * 60);
const DAYS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Day {
    date: NaiveDate,
    code: u64,
    max: f64,
    min: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Forecast {
    temperature: f64,
    code: u64,
    is_day: bool,
    days: Vec<Day>,
}

fn parse_forecast(v: &Value) -> Option<Forecast> {
    let now = v.get("current")?;
    let daily = v.get("daily")?;
    let list = |key: &str| daily.get(key)?.as_array();
    let (dates, codes) = (list("time")?, list("weather_code")?);
    let (max, min) = (list("temperature_2m_max")?, list("temperature_2m_min")?);
    let days = (0..dates.len())
        .map_while(|i| {
            Some(Day {
                date: dates[i].as_str()?.parse().ok()?,
                code: codes.get(i)?.as_u64()?,
                max: max.get(i)?.as_f64()?,
                min: min.get(i)?.as_f64()?,
            })
        })
        .collect();
    Some(Forecast {
        temperature: now.get("temperature_2m")?.as_f64()?,
        code: now.get("weather_code")?.as_u64()?,
        is_day: now.get("is_day").and_then(Value::as_u64) != Some(0),
        days,
    })
}

/// Full label ("Madrid, Comunidad de Madrid, España") and the place.
fn parse_places(v: &Value) -> Vec<(String, Place)> {
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    results
        .iter()
        .filter_map(|r| {
            let text = |key: &str| r.get(key).and_then(Value::as_str);
            let name = text("name")?.to_owned();
            let mut label = vec![name.as_str()];
            label.extend([text("admin1"), text("country")].into_iter().flatten());
            label.dedup();
            let label = label.join(", ");
            Some((
                label,
                Place {
                    latitude: r.get("latitude")?.as_f64()?,
                    longitude: r.get("longitude")?.as_f64()?,
                    name,
                },
            ))
        })
        .collect()
}

/// Icon and words for a WMO weather code.
fn describe(code: u64, is_day: bool) -> (Icon, &'static str) {
    match code {
        0 | 1 if is_day => (Icon::Sun, t("Despejado", "Clear")),
        0 | 1 => (Icon::Moon, t("Despejado", "Clear")),
        2 => (
            if is_day { Icon::PartCloud } else { Icon::Cloud },
            t("Intervalos nubosos", "Partly cloudy"),
        ),
        45 | 48 => (Icon::Fog, t("Niebla", "Fog")),
        51..=57 => (Icon::Rain, t("Llovizna", "Drizzle")),
        61..=67 | 80..=82 => (Icon::Rain, t("Lluvia", "Rain")),
        71..=77 | 85 | 86 => (Icon::Snow, t("Nieve", "Snow")),
        95..=99 => (Icon::Storm, t("Tormenta", "Thunderstorm")),
        _ => (Icon::Cloud, t("Nublado", "Cloudy")),
    }
}

/// `-0` never shows.
fn degrees(v: f64) -> String {
    format!("{}°", v.round() as i64)
}

fn get(agent: &ureq::Agent, url: &str, query: &[(&str, String)]) -> Option<Value> {
    let mut request = agent.get(url).header("User-Agent", "dynamic-island");
    for (key, value) in query {
        request = request.query(*key, value);
    }
    request.call().ok()?.body_mut().read_json().ok()
}

fn fetch(agent: &ureq::Agent, place: &Place) -> Option<Forecast> {
    let query = [
        ("latitude", place.latitude.to_string()),
        ("longitude", place.longitude.to_string()),
        ("current", "temperature_2m,weather_code,is_day".to_owned()),
        ("daily", "weather_code,temperature_2m_max,temperature_2m_min".to_owned()),
        ("timezone", "auto".to_owned()),
        ("forecast_days", DAYS.to_string()),
    ];
    parse_forecast(&get(agent, "https://api.open-meteo.com/v1/forecast", &query)?)
}

fn search(name: &str) -> Vec<(String, Place)> {
    let lang = match i18n::lang() {
        Lang::Es => "es",
        Lang::En => "en",
    };
    let query = [
        ("name", name.to_owned()),
        ("count", "4".to_owned()),
        ("language", lang.to_owned()),
    ];
    let found = get(
        &github::agent(),
        "https://geocoding-api.open-meteo.com/v1/search",
        &query,
    );
    found.as_ref().map(parse_places).unwrap_or_default()
}

/// `None` while nothing was searched.
type Found = Arc<Mutex<Option<Vec<(String, Place)>>>>;

pub struct Weather {
    data: Shared<Option<Forecast>>,
    place: Arc<Mutex<Option<Place>>>,
    input: String,
    found: Found,
}

impl Weather {
    pub fn new(ctx: &egui::Context, place: Option<Place>) -> Self {
        let place = Arc::new(Mutex::new(place));
        let asked = place.clone();
        let make = move || {
            let agent = github::agent();
            let mut last: Option<(Place, Instant, Forecast)> = None;
            // Runs every time the tab opens: only an old or another city's forecast is asked again.
            move || {
                let place = asked.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
                last = last.take().filter(|(p, ..)| *p == place);
                if last.as_ref().is_none_or(|(_, at, _)| at.elapsed() >= FRESH)
                    && let Some(new) = fetch(&agent, &place)
                {
                    last = Some((place, Instant::now(), new));
                }
                last.as_ref().map(|(.., forecast)| forecast.clone())
            }
        };
        Self {
            data: poll::spawn(ctx, FRESH, false, make),
            place,
            input: String::new(),
            found: Found::default(),
        }
    }

    pub fn set_visible(&self, on: bool) {
        self.data.set_active(on);
    }

    fn set_place(&mut self, place: Option<Place>) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
        self.input.clear();
        *self.found.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.data.wake();
    }

    /// The forecast, or the city picker until there is one. Returns the new choice, `Some(None)` to turn the weather off.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) -> Option<Option<Place>> {
        let mut choice = None;
        let place = self.place.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(place) = place {
            if view(ui, p, &place.name, self.data.get().as_ref()) {
                choice = Some(None);
            }
        } else {
            ui.label(
                RichText::new(t(
                    "Elige una ciudad para ver el tiempo",
                    "Pick a city to see the weather",
                ))
                .color(p.muted),
            );
            let hint = t("Ciudad, e Intro para buscar", "City, then Enter to search");
            let field = widgets::field(ui, p, &mut self.input, hint, 240.0);
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if entered && !self.input.trim().is_empty() {
                let (found, ctx, name) = (self.found.clone(), ui.ctx().clone(), self.input.trim().to_owned());
                std::thread::spawn(move || {
                    let places = search(&name);
                    *found.lock().unwrap_or_else(PoisonError::into_inner) = Some(places);
                    ctx.request_repaint();
                });
            }
            let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
            if found.as_ref().is_some_and(Vec::is_empty) {
                ui.label(RichText::new(t("Sin resultados", "No results")).small().color(p.muted));
            }
            for (label, place) in found.iter().flatten() {
                if ui.button(label).clicked() {
                    choice = Some(Some(place.clone()));
                }
            }
        }
        if let Some(place) = &choice {
            self.set_place(place.clone());
        }
        choice
    }
}

/// Now on top and one card per day below. True when the user removes the city.
fn view(ui: &mut egui::Ui, p: &Palette, city: &str, forecast: Option<&Forecast>) -> bool {
    ui.spacing_mut().item_spacing.y = 8.0;
    let (top, response) = ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
    let button = Rect::from_min_max(
        pos2(top.right() - 100.0, top.top() + 4.0),
        pos2(top.right(), top.top() + 28.0),
    );
    let removed = ui
        .place(button, egui::Button::new(t("Quitar ciudad", "Remove city")))
        .clicked();
    let paint = ui.painter().with_clip_rect(top.with_max_x(button.left() - 8.0));
    let y = top.center().y;
    let small = FontId::proportional(14.0);
    let Some(now) = forecast else {
        paint.text(
            pos2(top.left(), y - 10.0),
            Align2::LEFT_CENTER,
            city,
            FontId::proportional(18.0),
            p.fg,
        );
        let wait = t("Esperando a Open-Meteo.com…", "Waiting for Open-Meteo.com…");
        paint.text(pos2(top.left(), y + 12.0), Align2::LEFT_CENTER, wait, small, p.muted);
        return removed;
    };
    let credit = t("Datos de Open-Meteo.com", "Data by Open-Meteo.com");
    response.on_hover_text(credit);
    let (icon, words) = describe(now.code, now.is_day);
    icon.paint(&paint, pos2(top.left() + 30.0, y), 54.0, p.tint("yellow"));
    let big = FontId::new(64.0, theme::pixel());
    let at = paint.text(
        pos2(top.left() + 72.0, y),
        Align2::LEFT_CENTER,
        degrees(now.temperature),
        big,
        p.fg,
    );
    let x = at.right() + 14.0;
    paint.text(
        pos2(x, y - 10.0),
        Align2::LEFT_CENTER,
        city,
        FontId::proportional(18.0),
        p.fg,
    );
    paint.text(pos2(x, y + 12.0), Align2::LEFT_CENTER, words, small, p.muted);

    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::hover());
    response.on_hover_text(credit);
    let gap = 8.0;
    let width = (row.width() - gap * (DAYS - 1) as f32) / DAYS as f32;
    let paint = ui.painter();
    for (i, day) in now.days.iter().take(DAYS).enumerate() {
        let left = row.left() + (width + gap) * i as f32;
        // Half a pixel in, so the border is not cut at the edges.
        let card = Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height())).shrink(0.5);
        paint.rect(
            card,
            widgets::CARD_RADIUS,
            p.card,
            Stroke::new(1.0, p.border),
            StrokeKind::Inside,
        );
        let (x, y) = (card.center().x, card.center().y);
        let name = if i == 0 {
            t("Hoy", "Today").to_owned()
        } else {
            weekday(day.date)
        };
        paint.text(
            pos2(x, y - 34.0),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.0),
            p.muted,
        );
        describe(day.code, true)
            .0
            .paint(paint, pos2(x, y - 4.0), 28.0, p.tint("cyan"));
        let font = theme::mono(12.0);
        paint.text(
            pos2(x - 4.0, y + 32.0),
            Align2::RIGHT_CENTER,
            degrees(day.max),
            font.clone(),
            p.fg,
        );
        paint.text(
            pos2(x + 4.0, y + 32.0),
            Align2::LEFT_CENTER,
            degrees(day.min),
            font,
            p.muted,
        );
    }
    removed
}

fn weekday(date: NaiveDate) -> String {
    match i18n::lang() {
        Lang::Es => WEEKDAYS[date.weekday().num_days_from_monday() as usize]
            .chars()
            .take(3)
            .collect(),
        Lang::En => date.format("%a").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_tab_without_scrolling() {
        let day = |d| Day {
            date: NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
            code: 61,
            max: -10.0,
            min: -20.0,
        };
        let forecast = Forecast {
            temperature: -20.0,
            code: 95,
            is_day: true,
            days: (20..27).map(day).collect(),
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for data in [Some(&forecast), None] {
            let mut used = Rect::NOTHING;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                used = ui
                    .scope(|ui| {
                        ui.set_max_width(530.0);
                        let city = "Las Palmas de Gran Canaria, a very long city name";
                        view(ui, &theme::palette(egui::Theme::Dark), city, data);
                    })
                    .response
                    .rect;
            });
            out.textures_delta.clear();
            let height = if data.is_some() { 192.0 } else { 80.0 };
            assert_eq!(used.height(), height, "nothing overlaps");
            assert!(used.width() <= 530.0, "{used:?}");
        }
    }
    use serde_json::json;

    #[test]
    fn reads_a_forecast() {
        let v = json!({
            "current": {"temperature_2m": 8.1, "weather_code": 2, "is_day": 0},
            "daily": {"time": ["2026-12-22", "2026-12-23"], "weather_code": [3, 61],
                      "temperature_2m_max": [11.9, 12.0], "temperature_2m_min": [6.0, null]}
        });
        let f = parse_forecast(&v).unwrap();
        assert_eq!((f.temperature, f.code, f.is_day), (8.1, 2, false));
        assert_eq!(f.days.len(), 1, "a day with a gap is left out");
        assert_eq!(parse_forecast(&json!({"error": true})), None);
    }

    #[test]
    fn reads_places() {
        let v = json!({"results": [
            {"name": "Madrid", "latitude": 40.4, "longitude": -3.7, "admin1": "Madrid", "country": "España"},
            {"name": "Nowhere"}
        ]});
        let places = parse_places(&v);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].0, "Madrid, España");
        assert!(parse_places(&json!({"generationtime_ms": 0.2})).is_empty());
    }

    #[test]
    fn describes_codes() {
        assert_eq!(describe(0, true).0, Icon::Sun);
        assert_eq!(describe(0, false).0, Icon::Moon);
        assert_eq!(describe(65, true).0, Icon::Rain);
        assert_eq!(describe(3, true).0, Icon::Cloud);
        assert_eq!((degrees(-0.4), degrees(7.5)), ("0°".into(), "8°".into()));
    }
}
