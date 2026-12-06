//! The weather from Open-Meteo (no key; CC BY 4.0: the credit shows wherever the weather does)
//! and its geocoding (a place found by name). Read with the IDN library's HTTP client under
//! the feeds' address policy. A server reads only with [`OpenMeteo`] addresses
//! ([`crate::ServerConfig::open_meteo`]: the `vesper` binary passes Open-Meteo's; tests none,
//! so a test server never reaches the internet).
//!
//! The answer is turned into [`SignageWeather`]: the weather now, today's high and low, and
//! the next days, each with its WMO code in words ([`summary`]) and an icon name ([`icon`]).

use protocol::{SignagePlace, SignageWeather, SignageWeatherDay};
use serde_json::Value;
use std::time::Duration;

/// The credit shown with the weather.
pub const CREDIT: &str = "Weather data by Open-Meteo.com";
/// Open-Meteo's forecast API.
pub const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
/// Open-Meteo's geocoding API.
pub const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";
/// How often the forecast is read.
pub const REFRESH: Duration = Duration::from_secs(30 * 60);
/// After a failed read, the next try.
pub const RETRY: Duration = Duration::from_secs(5 * 60);
/// A forecast older than this isn't shown.
pub const STALE: Duration = Duration::from_secs(6 * 3600);
/// Days read: today and the next three.
pub const DAYS: usize = 4;

/// Where the weather and places are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenMeteo {
    /// The forecast API.
    pub forecast: String,
    /// The geocoding API.
    pub geocoding: String,
}

impl Default for OpenMeteo {
    /// Open-Meteo's own addresses.
    fn default() -> Self {
        OpenMeteo {
            forecast: FORECAST.into(),
            geocoding: GEOCODING.into(),
        }
    }
}

/// The largest answer taken (a forecast or a place search is a few KiB).
pub const MAX_ANSWER: usize = 1 << 20;

/// GETs a JSON answer the way feeds are read: IDN's HTTP client under the feeds' address
/// policy ([`super::feeds::may_connect`]: never this machine nor a link-local address; every
/// connection, redirects included, checked). An answer over [`MAX_ANSWER`] is refused while
/// it is read.
fn get(url: &str) -> Result<Value, String> {
    let policy =
        idn_open_protocol::web::httpc::Policy::default().allowing(super::feeds::may_connect);
    get_under(url, &policy)
}

/// [`get`] under `policy` (tests: a loopback server).
fn get_under(url: &str, policy: &idn_open_protocol::web::httpc::Policy) -> Result<Value, String> {
    let body = idn_open_protocol::web::httpc::get_with_up_to(
        url,
        Duration::from_secs(10),
        MAX_ANSWER,
        policy,
    )
    .map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| format!("not JSON: {e}"))
}

/// Encodes a query value.
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The forecast's address for a place.
pub fn forecast_url(base: &str, place: &SignagePlace, fahrenheit: bool) -> String {
    format!(
        "{base}?latitude={:.4}&longitude={:.4}&current=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &timezone=auto&forecast_days={DAYS}{}",
        place.latitude,
        place.longitude,
        if fahrenheit {
            "&temperature_unit=fahrenheit"
        } else {
            ""
        }
    )
}

/// Reads the forecast now (blocking).
pub fn read(
    base: &str,
    place: &SignagePlace,
    fahrenheit: bool,
    now_ms: u64,
) -> Result<SignageWeather, String> {
    parse_forecast(&get(&forecast_url(base, place, fahrenheit))?, now_ms)
}

/// A forecast answer as the weather now and the days.
pub fn parse_forecast(v: &Value, now_ms: u64) -> Result<SignageWeather, String> {
    let cur = v.get("current").ok_or("no current weather")?;
    let daily = v.get("daily").ok_or("no daily forecast")?;
    let column = |k: &str| daily.get(k).and_then(Value::as_array);
    let dates = column("time").ok_or("no forecast days")?;
    let (highs, lows) = (
        column("temperature_2m_max").ok_or("no temperature_2m_max")?,
        column("temperature_2m_min").ok_or("no temperature_2m_min")?,
    );
    let codes = column("weather_code");
    let rain = column("precipitation_probability_max");
    let mut days = Vec::new();
    for (i, d) in dates.iter().enumerate().take(DAYS) {
        // A day without its high or low (the API answers null past its range) ends the list.
        let (Some(high), Some(low)) = (
            highs.get(i).and_then(Value::as_f64),
            lows.get(i).and_then(Value::as_f64),
        ) else {
            break;
        };
        let code = codes
            .and_then(|c| c.get(i))
            .and_then(Value::as_i64)
            .map_or(-1, |c| c as i32);
        days.push(SignageWeatherDay {
            date: d.as_str().unwrap_or_default().to_string(),
            code,
            summary: summary(code).into(),
            icon: icon(code, true).into(),
            high,
            low,
            precipitation: rain
                .and_then(|r| r.get(i))
                .and_then(Value::as_f64)
                .map(|p| p.clamp(0.0, 100.0).round() as u8),
        });
    }
    let today = days.first().ok_or("no forecast for today")?;
    let temperature = cur
        .get("temperature_2m")
        .and_then(Value::as_f64)
        .ok_or("no temperature now")?;
    let code = cur
        .get("weather_code")
        .and_then(Value::as_i64)
        .map_or(-1, |c| c as i32);
    // `is_day` is 1 or 0; missing: day.
    let day = cur.get("is_day").and_then(Value::as_i64) != Some(0);
    Ok(SignageWeather {
        temperature,
        high: today.high,
        low: today.low,
        summary: summary(code).into(),
        code,
        icon: icon(code, day).into(),
        days,
        read_at: now_ms,
        credit: CREDIT.into(),
    })
}

/// Places found by name (blocking).
pub fn places(base: &str, q: &str) -> Result<Vec<SignagePlace>, String> {
    let url = format!(
        "{base}?name={}&count=8&language=en&format=json",
        enc(q.trim())
    );
    Ok(parse_places(&get(&url)?))
}

/// A geocoding answer as places ("Name, Region, Country").
pub fn parse_places(v: &Value) -> Vec<SignagePlace> {
    let Some(list) = v.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
            let mut name = s("name")?.to_string();
            for k in ["admin1", "country"] {
                if let Some(x) = s(k) {
                    name.push_str(", ");
                    name.push_str(x);
                }
            }
            Some(SignagePlace {
                name,
                latitude: r.get("latitude")?.as_f64()?,
                longitude: r.get("longitude")?.as_f64()?,
            })
        })
        .collect()
}

/// A WMO weather code in words.
pub fn summary(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Freezing fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Heavy drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Light showers",
        81 => "Showers",
        82 => "Heavy showers",
        85 => "Snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => "",
    }
}

/// A WMO weather code's icon name (`day`: the sun is up; at night clear skies show the
/// moon). `""`: an unknown code.
pub fn icon(code: i32, day: bool) -> &'static str {
    match code {
        0 | 1 if day => "clear",
        0 | 1 => "clear-night",
        2 if day => "partly-cloudy",
        2 => "partly-cloudy-night",
        3 => "cloudy",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        61 | 63 | 65 | 80..=82 => "rain",
        56 | 57 | 66 | 67 => "freezing-rain",
        71 | 73 | 75 | 77 | 85 | 86 => "snow",
        95 | 96 | 99 => "thunderstorm",
        _ => "",
    }
}

/// Every icon name [`icon`] gives.
pub const ICONS: [&str; 11] = [
    "clear",
    "clear-night",
    "partly-cloudy",
    "partly-cloudy-night",
    "cloudy",
    "fog",
    "drizzle",
    "rain",
    "freezing-rain",
    "snow",
    "thunderstorm",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A synthetic forecast answer, shaped as Open-Meteo's for [`forecast_url`]'s request.
    fn answer() -> Value {
        json!({
            "latitude": 39.8, "longitude": -89.64, "generationtime_ms": 0.1,
            "utc_offset_seconds": -21600, "timezone": "America/Chicago",
            "timezone_abbreviation": "GMT-6", "elevation": 180.0,
            "current_units": {"time": "iso8601", "interval": "seconds",
                "temperature_2m": "°F", "weather_code": "wmo code", "is_day": ""},
            "current": {"time": "2026-11-25T10:00", "interval": 900,
                "temperature_2m": 47.4, "weather_code": 61, "is_day": 1},
            "daily_units": {"time": "iso8601", "weather_code": "wmo code",
                "temperature_2m_max": "°F", "temperature_2m_min": "°F",
                "precipitation_probability_max": "%"},
            "daily": {
                "time": ["2026-11-25", "2026-11-26", "2026-11-27", "2026-11-28"],
                "weather_code": [61, 3, 0, 73],
                "temperature_2m_max": [52.1, 49.0, 55.6, 33.0],
                "temperature_2m_min": [38.2, 36.5, 40.0, 25.4],
                "precipitation_probability_max": [80, 15, 0, null]
            }
        })
    }

    /// Serves each of `bodies` once, in order, on a loopback port, as HTTP/1.1 answers
    /// with a `Content-Length`; the base URL.
    fn serve(bodies: Vec<Vec<u8>>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut c, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = c.write_all(head.as_bytes());
                let _ = c.write_all(&body);
            }
        });
        url
    }

    /// An answer is taken up to 1 MiB; a larger one (a misconfigured or hostile endpoint) is
    /// refused while it is read (IDN's `get_with_up_to`), also when it is valid JSON.
    #[test]
    fn an_answer_over_a_mebibyte_is_refused() {
        let ok = serde_json::to_vec(&answer()).unwrap();
        // Exactly at the limit is still read.
        let mut at = b"\"".to_vec();
        at.resize(MAX_ANSWER - 1, b'y');
        at.push(b'"');
        assert_eq!(at.len(), MAX_ANSWER);
        // Valid JSON just over the limit: `{"pad":"xxx…"}`.
        let big = serde_json::to_vec(&json!({ "pad": "x".repeat(MAX_ANSWER) })).unwrap();
        assert!(big.len() > MAX_ANSWER);
        let url = serve(vec![ok, at, big, b"nope".to_vec()]);
        // The test server is this machine: a policy that lets any address.
        let any = idn_open_protocol::web::httpc::Policy::default();
        assert_eq!(get_under(&url, &any).unwrap(), answer());
        assert!(get_under(&url, &any).unwrap().is_string());
        let e = get_under(&url, &any).unwrap_err();
        assert!(
            e.contains("limit") && !e.contains("not JSON"),
            "refused for the limit: {e}"
        );
        assert!(get_under(&url, &any).unwrap_err().contains("not JSON"));
        // The feeds' policy never reaches this machine.
        assert!(get(&url).is_err());
    }

    #[test]
    fn a_forecast_reads_as_the_weather_now_and_the_days() {
        let w = parse_forecast(&answer(), 42).unwrap();
        assert_eq!((w.temperature, w.high, w.low), (47.4, 52.1, 38.2));
        assert_eq!(
            (w.code, w.summary.as_str(), w.icon.as_str()),
            (61, "Light rain", "rain")
        );
        assert_eq!((w.read_at, w.credit.as_str()), (42, CREDIT));
        assert_eq!(w.days.len(), 4);
        let t = &w.days[1];
        assert_eq!(t.date, "2026-11-26");
        assert_eq!(
            (t.code, t.summary.as_str(), t.icon.as_str()),
            (3, "Overcast", "cloudy")
        );
        assert_eq!((t.high, t.low, t.precipitation), (49.0, 36.5, Some(15)));
        assert_eq!(w.days[3].summary, "Snow");
        assert_eq!(w.days[3].precipitation, None);
        assert_eq!(w.days[0].precipitation, Some(80));
    }

    #[test]
    fn a_night_forecast_and_broken_answers() {
        let mut v = answer();
        v["current"]["weather_code"] = json!(0);
        v["current"]["is_day"] = json!(0);
        let w = parse_forecast(&v, 0).unwrap();
        assert_eq!(
            (w.summary.as_str(), w.icon.as_str()),
            ("Clear", "clear-night")
        );
        // The days always show the day's icon.
        assert_eq!(w.days[2].icon, "clear");
        // A day without its temperatures ends the list.
        v["daily"]["temperature_2m_max"][2] = Value::Null;
        assert_eq!(parse_forecast(&v, 0).unwrap().days.len(), 2);
        assert!(parse_forecast(&json!({"current": {}}), 0).is_err());
        let mut v = answer();
        v["current"]["temperature_2m"] = Value::Null;
        assert!(parse_forecast(&v, 0).is_err());
        let mut v = answer();
        v["daily"]["time"] = json!([]);
        assert!(parse_forecast(&v, 0).is_err());
    }

    #[test]
    fn wmo_codes_in_words_and_icons() {
        let cases = [
            (0, "Clear", "clear"),
            (1, "Mainly clear", "clear"),
            (2, "Partly cloudy", "partly-cloudy"),
            (3, "Overcast", "cloudy"),
            (45, "Fog", "fog"),
            (48, "Freezing fog", "fog"),
            (51, "Light drizzle", "drizzle"),
            (55, "Heavy drizzle", "drizzle"),
            (57, "Freezing drizzle", "freezing-rain"),
            (61, "Light rain", "rain"),
            (63, "Rain", "rain"),
            (65, "Heavy rain", "rain"),
            (66, "Freezing rain", "freezing-rain"),
            (71, "Light snow", "snow"),
            (75, "Heavy snow", "snow"),
            (77, "Snow grains", "snow"),
            (80, "Light showers", "rain"),
            (82, "Heavy showers", "rain"),
            (85, "Snow showers", "snow"),
            (95, "Thunderstorm", "thunderstorm"),
            (99, "Thunderstorm with hail", "thunderstorm"),
        ];
        for (code, words, name) in cases {
            assert_eq!((summary(code), icon(code, true)), (words, name), "{code}");
            assert!(ICONS.contains(&icon(code, false)), "{code}");
        }
        assert_eq!(icon(2, false), "partly-cloudy-night");
        assert_eq!(icon(3, false), "cloudy");
        for unknown in [-1, 4, 50, 100] {
            assert_eq!((summary(unknown), icon(unknown, true)), ("", ""));
        }
    }

    #[test]
    fn places_and_addresses() {
        let v = json!({"results": [
            {"name": "Springfield", "admin1": "Illinois", "country": "United States",
             "country_code": "US", "latitude": 39.8, "longitude": -89.64},
            {"name": "Nowhere"}
        ]});
        let p = parse_places(&v);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Springfield, Illinois, United States");
        assert!(parse_places(&json!({})).is_empty());
        let url = forecast_url(FORECAST, &p[0], true);
        assert!(url.contains("latitude=39.8000&longitude=-89.6400"), "{url}");
        assert!(
            url.contains("&current=temperature_2m,weather_code,is_day&"),
            "{url}"
        );
        assert!(url.contains("&forecast_days=4"), "{url}");
        assert!(url.ends_with("&temperature_unit=fahrenheit"));
        assert!(!forecast_url(FORECAST, &p[0], false).contains("fahrenheit"));
        assert_eq!(enc("Saint-Lô ok"), "Saint-L%C3%B4%20ok");
    }
}
